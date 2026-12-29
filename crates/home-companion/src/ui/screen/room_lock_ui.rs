// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of "Only its own room" ([`crate::room_lock`]): the pages and Home Assistant's
//! view behind the PIN, the pad wherever it opens, Settings → Only its own room, and what the brain
//! is told of it.
//!
//! - Which pages are free is [`LOCK_PAGES`], the only list: the layout asks it (`page-free`) and
//!   draws nothing of a page that is not, whoever opened it and however; the change then comes to
//!   [`Ui::page_passes`], before the page starts anything, which puts the page before back and
//!   opens the pad. A page missing from the list asks for the PIN and fails a test.
//! - The right PIN opens the pages until a free one is on screen (the home, More), Home
//!   Assistant's view closes, the screen goes off or mirrors a phone, or nobody touches it for
//!   [`UNLOCK_IDLE`]. It opens the view alone when it was typed for the view. Turning the mode off
//!   and changing its PIN ask for it once more: whoever finds the page open cannot.
//! - A page the device opens by itself (after a restart, at the end of a mirroring) neither asks
//!   for the PIN nor goes round it: it does not open. An update's restart has a page of its own to
//!   look at (`updating`), with nothing of the Updates page to touch.
//! - The brain is what holds the voice to the room: the core sends no speech until it has said that
//!   it does ([`LockUi::held`]).
//! - The pad takes the PIN from fingers only: never from a voice, and the remote screen neither
//!   sees nor touches it (remote_ui.rs: its dialogs, its page and every question are hidden).

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::ha_ui::PAGE_HOLD;
use super::panel_ui::ASK_READY_AFTER;
use super::{Screen, Ui, word};
use crate::brain_link::{self, Via, View};
use crate::core::{Phase, UiEvent};
use crate::ha::setup::seal::{Gap, Seal};
use crate::panel::sessions::{Now, system_random};
use crate::room_lock::{Check, PIN_LEN, RoomLock};
use crate::ui::house::POPUP_NAMES;
use crate::ui::{PinView, RoomLockView};

/// The pages stay open this long without a touch ([`Ui::unlock_idle`]).
pub(super) const UNLOCK_IDLE: Duration = Duration::from_secs(2 * 60);
/// A pad opened by a touch and left alone closes.
const PAD_IDLE: Duration = Duration::from_secs(60);
/// A view asked by voice waits this long for the conversation to end before its pad.
const VIEW_WAITS: Duration = Duration::from_secs(60);
/// A pass for the view that never opened (its helper is down) is good this long.
const VIEW_OPENS: Duration = Duration::from_secs(20);

pub(super) const PAGE: &str = "room-lock";

/// Every page of the screen (companion.slint) and whether it is free with the device held to its
/// room: what a child uses, and nothing that changes the device, shows what was said to it or
/// lets anyone in. A page missing here asks for the PIN ([`page_free`]) and fails a test, so a
/// page added later is decided, not born open.
const LOCK_PAGES: &[(&str, bool)] = &[
    ("home", true),
    ("altro", true),
    ("board", true),
    ("timers", true),
    ("reminders", true),
    ("shopping", true),
    ("notes", true),
    ("to-check", true),
    ("intercom", true),
    ("weather", true),
    ("city", true),
    ("trends", true),
    ("music", true),
    ("radio", true),
    ("stations", true),
    ("sounds", true),
    ("what", true),
    ("camera", true),
    ("photo", true),
    ("photos", true),
    // Someone's phone, shown by that phone: nothing of the device's. What is under it goes home
    // when it starts, so its end opens nothing.
    ("mirror", true),
    // An install under way after its restart, to look at: no button on it, and it goes home by
    // itself when there is none (screen.rs, `watch_update`). The Updates page asks for the PIN.
    ("updating", true),
    ("settings", false),
    ("language", false),
    ("screen", false),
    ("widgets", false),
    ("poses", false),
    ("usage", false),
    ("ha-lists", false),
    ("memories", false),
    ("chat", false),
    ("panel", false),
    (PAGE, false),
    ("setup", false),
    ("ha", false),
    ("ha-pick", false),
    ("welcome", false),
    ("find-ha", false),
    ("update", false),
];

/// Every dialog, and whether it stays when the pages lock again: the ones of the pages behind the
/// PIN go with them (a dialog is drawn over any page, its button works from there too).
const LOCK_DIALOGS: &[(&str, bool)] = &[
    ("", true),
    ("pin", true),
    ("new-timer", true),
    ("new-alarm", true),
    ("photo-delete", true),
    ("update-result", true),
    ("board-intro", true),
    // Someone is at the door, not in the settings: they answer for themselves.
    ("panel-ask", true),
    ("remote-ask", true),
    ("suspend", false),
    ("update", false),
    ("unlink", false),
    ("forget", false),
    ("clear", false),
    ("remote-confirm-off", false),
    ("panel-revoke-all", false),
];

fn listed(list: &[(&str, bool)], name: &str) -> bool {
    list.iter().any(|(n, free)| *n == name && *free)
}

pub(super) fn page_free(page: &str) -> bool {
    listed(LOCK_PAGES, page)
}

/// What the pad was opened for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Wanted {
    Page(String),
    /// "Repair" from the home: Home Assistant's page, repairing already (`view` as asked).
    FixHa(bool),
    /// Home Assistant's view, its button.
    HaView,
    /// The view at what the brain was asked for.
    Show(View),
    /// Settings → Only its own room: "Turn off".
    TurnOff,
    /// The same page: "Change the PIN".
    ChangePin,
    /// "Cancel" on commands for later that are not wholly about the room (their ids and names),
    /// on their page or on the card of one just made. It opens no page.
    CancelLater {
        commands: Vec<(String, String)>,
        on_page: bool,
    },
}

/// Which pad is open: one at a time takes the keys, the one drawn on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pad {
    /// The brain's question on screen.
    Ask(i64),
    /// A browser asks to be let in.
    Browser,
    /// Something behind the PIN was touched ([`Wanted`]).
    Door,
    /// Settings → Only its own room: a new PIN.
    New,
}

/// Settings → Only its own room: where the new PIN stands.
#[derive(Debug, Clone, Default, PartialEq)]
enum Step {
    #[default]
    Idle,
    First,
    /// Typed once: this.
    Again(String),
}

/// The device's room, as the brain says.
#[derive(Debug, Clone, Default, PartialEq)]
enum Here {
    #[default]
    Asking,
    Room(String, String),
    /// The device has no area in Home Assistant.
    None,
    /// The brain cannot tell now (Home Assistant does not answer, the satellite is not known yet).
    Unknown,
    NoBrain,
    /// A brain that does not know the mode.
    OldBrain,
}

pub(super) struct LockUi {
    pub(super) lock: RoomLock,
    /// The pages are open since.
    unlocked: Option<Instant>,
    /// Home Assistant's view may be on screen, since.
    view_pass: Option<Instant>,
    /// The last page let through.
    pub(super) page_seen: String,
    pad: Option<Pad>,
    pad_since: Instant,
    key_at: Instant,
    typed: String,
    /// The last PIN was wrong: tries left.
    wrong: Option<u32>,
    wanted: Option<Wanted>,
    /// A view asked by voice, waiting for the conversation to end.
    view_waits: Option<(View, Instant)>,
    step: Step,
    differs: bool,
    not_saved: bool,
    here: Here,
    /// The setup's last answer on the voice (None: asked, not come yet), and where it comes.
    seal: Option<Seal>,
    seal_from: Option<Receiver<Seal>>,
    told: Told,
}

/// What the brain knows of the room (None: the mode is off), as far as the body can tell, and so
/// what it is to be told ([`Ui::tell_brain`]). It answers each request, in their order.
#[derive(Debug, Default)]
struct Told {
    /// The brain is there: nothing is sent to one that is not, it hears when it comes.
    present: bool,
    /// As it last took it, on this connection.
    known: Option<Option<String>>,
    /// Not answered yet; `stale`: sent before this connection, to a brain that may have gone.
    sent: VecDeque<Option<String>>,
    stale: bool,
    /// It was said in the log that it does not take it: once until it does.
    complained: bool,
}

impl Told {
    /// The brain came or went: whatever it knew, it is told again.
    fn connected(&mut self, present: bool) {
        self.present = present;
        self.known = None;
        self.stale = true;
        self.complained = false;
    }

    /// What to send it now, if anything, for it to hold `want` (None: the file cannot be read, it
    /// keeps what it knows). Asked at every change and every minute.
    fn next(&mut self, want: Option<Option<String>>) -> Option<Option<String>> {
        let want = want.filter(|_| self.present)?;
        let last = self.sent.back().filter(|_| !self.stale);
        if last.or(self.known.as_ref()) == Some(&want) {
            return None;
        }
        self.stale = false;
        self.sent.push_back(want.clone());
        Some(want)
    }

    /// Its answer to the oldest request. True: not taken, to be said in the log.
    fn answered(&mut self, answer: Option<&Value>) -> bool {
        let Some(sent) = self.sent.pop_front() else {
            return false;
        };
        // A brain that does not know the mode holds nothing: right when it is off. Any other No
        // to that is one that still holds the room (it could not save).
        let took = answer
            .is_some_and(|a| a["ok"] == true || (sent.is_none() && brain_link::unknown_command(a)));
        self.known = took.then_some(sent);
        let say = !took && !self.complained;
        self.complained = !took;
        say
    }
}

impl LockUi {
    pub(super) fn new(dir: Option<&std::path::Path>) -> LockUi {
        let now = Instant::now();
        LockUi {
            lock: dir
                .map(|d| RoomLock::load(d, Now::system()))
                .unwrap_or_default(),
            unlocked: None,
            view_pass: None,
            page_seen: "home".into(),
            pad: None,
            pad_since: now,
            key_at: now,
            typed: String::new(),
            wrong: None,
            wanted: None,
            view_waits: None,
            step: Step::Idle,
            differs: false,
            not_saved: false,
            here: Here::Asking,
            seal: None,
            seal_from: None,
            told: Told::default(),
        }
    }

    /// The room the brain is to hold the device to; None: the file cannot be read, and the brain
    /// keeps the one it knows.
    fn wanted_room(&self) -> Option<Option<String>> {
        if self.lock.broken() {
            return None;
        }
        Some(self.lock.room().map(|(a, _)| a.to_string()))
    }

    /// The brain has said, on this connection, that it holds the device to the room of the file.
    /// Never with a file that cannot be read: which room it was is not known here, and a brain
    /// that lost it too would hold none.
    fn held(&self) -> bool {
        let taken = self.told.known.as_ref().and_then(Option::as_deref);
        self.lock
            .room()
            .is_some_and(|(area, _)| taken == Some(area))
    }
}

/// "4:32".
fn minutes(left: Duration) -> String {
    let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    format!("{}:{:02}", s / 60, s % 60)
}

/// What the pad says over a "Cancel" on commands for later: their names (at most
/// [`POPUP_NAMES`], none so long that the keys leave the screen).
fn cancel_why(l: &locale::Locale, commands: &[(String, String)]) -> (String, String) {
    let shown = commands.len().min(POPUP_NAMES);
    let most = 90 / shown.max(1);
    let mut names: Vec<String> = commands
        .iter()
        .take(shown)
        .map(|(_, n)| shorter(n, most))
        .collect();
    if commands.len() > shown {
        let rest = (commands.len() - shown).to_string();
        names.push(l.text("house_others").replace("{n}", &rest));
    }
    (
        l.text("later_pin_title")
            .replace("{name}", &names.join(", ")),
        l.text("later_pin_text").to_string(),
    )
}

/// `s` in at most `most` characters, "…" at its end when it is longer.
fn shorter(s: &str, most: usize) -> String {
    if s.chars().count() <= most {
        return s.to_string();
    }
    let cut: String = s.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// How to reset a file nobody can read, its path whole on a line of its own.
fn broken_text(l: &locale::Locale, file: &str) -> String {
    l.text("pin_broken")
        .replace(" {file}", &format!("\n{file}"))
}

impl<S: Screen> Ui<S> {
    pub(super) fn wire_room_lock(self: &Rc<Self>) {
        self.screen.on_page_free(|p| page_free(&p));
        let ui = Rc::downgrade(self);
        self.screen.on_pin_key(move |k| {
            if let Some(ui) = ui.upgrade() {
                ui.pin_key(&k);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_room_lock_action(move |a| {
            if let Some(ui) = ui.upgrade() {
                ui.room_lock_action(&a);
            }
        });
        self.show_room_lock();
    }

    // ---- What is open ------------------------------------------------------------------------

    /// The device is held to its room.
    pub(super) fn room_locked(&self) -> bool {
        self.room_lock.borrow().lock.on()
    }

    /// `page` may be on screen now.
    pub(super) fn page_allowed(&self, page: &str) -> bool {
        let r = self.room_lock.borrow();
        !r.lock.on() || r.unlocked.is_some() || page_free(page)
    }

    /// Home Assistant's view may be on screen now.
    pub fn view_allowed(&self) -> bool {
        let r = self.room_lock.borrow();
        !r.lock.on() || r.unlocked.is_some() || r.view_pass.is_some()
    }

    /// Home Assistant's button: false when the view waits for the PIN (the pad is open). From
    /// pages that are open the view opens, and stays when they lock behind it.
    pub fn view_may_open(&self) -> bool {
        if self.view_allowed() {
            self.pass_view();
            return true;
        }
        self.ask_pin(Wanted::HaView);
        false
    }

    /// The view may stay open when the pages lock (it is about to open from one of them).
    pub(super) fn pass_view(&self) {
        let mut r = self.room_lock.borrow_mut();
        if r.lock.on() && r.view_pass.is_none() {
            r.view_pass = Some(Instant::now());
        }
    }

    /// Home Assistant's view closed, not to come back by itself.
    pub fn view_closed(&self) {
        self.lock_all("the view closed");
    }

    /// The properties the layout's gate reads.
    fn show_room_lock(&self) {
        let (on, open) = {
            let r = self.room_lock.borrow();
            (r.lock.on(), r.unlocked.is_some())
        };
        self.screen.set_room_lock(on && !open, on);
        self.refresh_room_lock();
    }

    fn unlock(&self) {
        {
            let mut r = self.room_lock.borrow_mut();
            r.unlocked = r.lock.on().then(Instant::now);
        }
        self.show_room_lock();
    }

    /// The pages lock again; one behind the PIN goes home, with its dialogs (the Updates page
    /// with an install under way: to [`super::UPDATING`]).
    pub(super) fn lock_pages(&self, why: &str) {
        let was = {
            let mut r = self.room_lock.borrow_mut();
            let was = r.unlocked.take().is_some();
            if !r.lock.on() {
                return;
            }
            r.step = Step::Idle;
            was
        };
        let page = self.screen.get_page();
        let behind = !page_free(&page);
        if !was && !behind {
            return;
        }
        log::info!(event = "room_lock", open = false, why; "room lock: the pages ask for the PIN again ({why})");
        self.show_room_lock();
        // The QR code that lets a browser in is worth nothing off its page.
        if let Ok(mut s) = self.panel_sessions.try_borrow_mut() {
            s.drop_ticket();
        }
        if !listed(LOCK_DIALOGS, &self.screen.get_dialog()) {
            self.screen.set_dialog("");
        }
        if page == "update" && self.update_to_watch() {
            // An install under way stays in sight, on the page that needs no PIN.
            self.go_to(super::UPDATING);
        } else if behind {
            self.go_to("home");
        }
    }

    fn lock_all(&self, why: &str) {
        {
            let mut r = self.room_lock.borrow_mut();
            r.view_pass = None;
            r.view_waits = None;
        }
        self.lock_pages(why);
    }

    /// The screen goes off, or shows something else than itself: locked, and no pad left open.
    pub(super) fn lock_away(&self, why: &str) {
        if self.room_locked() {
            self.close_door();
            self.lock_all(why);
        }
    }

    fn go_to(&self, page: &str) {
        self.screen.set_page(page);
        if let Some(me) = self.this.borrow().upgrade() {
            me.on_page(page);
        }
    }

    /// The page just opened may stay. If not the one before is back, nothing of the new one has
    /// started, and the pad is open for it.
    pub(super) fn page_passes(&self, page: &str) -> bool {
        if self.page_allowed(page) {
            let (moved, setting) = {
                let mut r = self.room_lock.borrow_mut();
                let moved = std::mem::replace(&mut r.page_seen, page.to_string()) != page;
                (moved, r.step != Step::Idle && page != PAGE)
            };
            if setting {
                self.room_lock.borrow_mut().step = Step::Idle;
                self.drop_pad(Pad::New);
            }
            if moved && self.opts.demo.is_none() && self.screen.get_dialog() == "pin" {
                // Something else opened a page of its own over it ("take a photo").
                self.close_door();
            }
            if page_free(page) {
                self.lock_pages(page);
            }
            return true;
        }
        self.back_pending.take();
        let before = {
            let r = self.room_lock.borrow();
            let gone =
                r.page_seen == crate::ui::mirror::PAGE && self.desk.borrow().mirror.is_none();
            if gone || !page_free(&r.page_seen) {
                "home".to_string()
            } else {
                r.page_seen.clone()
            }
        };
        self.screen.set_page(&before);
        self.sync_remote();
        self.ask_pin(Wanted::Page(page.to_string()));
        false
    }

    // ---- The pad -----------------------------------------------------------------------------

    /// The pad over what is on screen, for `w`.
    pub(super) fn ask_pin(&self, w: Wanted) {
        self.reload_room_lock();
        if !self.room_locked() {
            self.pass(w, Via::Screen);
            return;
        }
        log::info!(event = "room_lock", asks = true; "room lock: {w:?} waits for the PIN");
        {
            let mut r = self.room_lock.borrow_mut();
            r.wanted = Some(w);
            r.key_at = Instant::now();
        }
        self.drop_pad(Pad::Door);
        self.screen.set_control_open(false);
        self.screen.set_dialog("pin");
        self.render_pin();
    }

    /// The pad `which` opens anew, or has closed: nothing typed in it stays for the next one,
    /// whose first moment starts then.
    fn drop_pad(&self, which: Pad) {
        let mut r = self.room_lock.borrow_mut();
        if r.pad == Some(which) {
            r.pad = None;
            r.typed.clear();
            r.wrong = None;
        }
    }

    /// The same for a browser's request (panel_ui.rs opens and closes its dialog).
    pub(super) fn drop_browser_pad(&self) {
        self.drop_pad(Pad::Browser);
    }

    fn close_door(&self) {
        self.room_lock.borrow_mut().wanted = None;
        self.drop_pad(Pad::Door);
        if self.screen.get_dialog() == "pin" {
            self.screen.set_dialog("");
        }
    }

    /// The PIN was right (or the mode is off by now, `via` the screen): what it was asked for.
    fn pass(&self, w: Wanted, via: Via) {
        self.close_door();
        match w {
            Wanted::Page(p) => {
                self.unlock();
                self.screen.set_page(&p);
                if let Some(me) = self.this.borrow().upgrade() {
                    me.on_page(&p);
                }
            }
            Wanted::FixHa(view) => {
                self.unlock();
                self.fix_home_assistant(view);
            }
            Wanted::HaView => {
                self.pass_view();
                crate::ui::webview::request_open();
            }
            Wanted::Show(v) => {
                self.pass_view();
                crate::ui::webview::request_view(v);
            }
            Wanted::TurnOff => self.turn_off(),
            Wanted::ChangePin => {
                if self.room_locked() {
                    self.room_lock.borrow_mut().step = Step::First;
                }
                self.refresh_room_lock();
            }
            Wanted::CancelLater { commands, on_page } => {
                for (id, name) in &commands {
                    let card = (!on_page).then_some(name.as_str());
                    self.cancel_later(id, card, via);
                }
            }
        }
    }

    /// A view the brain asks for: open already, or its pad once the conversation is over.
    pub(super) fn view_by_voice(&self, v: View) {
        if self.view_allowed() {
            self.pass_view();
            crate::ui::webview::request_view(v);
            return;
        }
        log::info!(event = "show_view", shown = false; "brain: {v:?} waits for the PIN");
        self.room_lock.borrow_mut().view_waits = Some((v, Instant::now()));
    }

    fn pad_now(&self) -> Option<Pad> {
        let ask = self
            .house
            .borrow()
            .ask
            .as_ref()
            .filter(|a| a.needs_pin && !a.working())
            .map(|a| a.id);
        if let Some(id) = ask {
            return Some(Pad::Ask(id));
        }
        match self.screen.get_dialog().as_str() {
            "panel-ask" if self.room_locked() => return Some(Pad::Browser),
            "pin" => return Some(Pad::Door),
            _ => {}
        }
        let choosing = self.room_lock.borrow().step != Step::Idle;
        (choosing && self.screen.get_page() == PAGE).then_some(Pad::New)
    }

    /// The pad as it is now: which one, its dots, what it says. Another pad starts empty.
    pub(super) fn render_pin(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let pad = self.pad_now();
        let view = {
            let mut r = self.room_lock.borrow_mut();
            if r.pad != pad {
                r.pad = pad;
                r.pad_since = Instant::now();
                r.typed.clear();
                r.wrong = None;
            }
            if self.screen.get_dialog() != "pin" {
                r.wanted = None;
            }
            let Some(pad) = pad else { return };
            let l = self.locale.borrow();
            let mut v = PinView {
                dots: r.typed.len(),
                message: match r.wrong {
                    Some(left) => l.text("pin_wrong").replace("{n}", &left.to_string()),
                    None => l.text("pin_hint").to_string(),
                },
                bad: r.wrong.is_some(),
                closed: None,
                why: match &r.wanted {
                    Some(Wanted::CancelLater { commands, .. }) if pad == Pad::Door => {
                        cancel_why(&l, commands)
                    }
                    _ => Default::default(),
                },
            };
            if pad == Pad::New {
                v.bad = r.differs;
                v.message = if r.differs {
                    l.text("pin_differs").to_string()
                } else {
                    String::new()
                };
            } else if r.lock.broken() {
                let file = self
                    .opts
                    .state_dir
                    .as_ref()
                    .map(|d| d.join(crate::room_lock::FILE).display().to_string())
                    .unwrap_or_default();
                v.closed = Some((String::new(), broken_text(&l, &file)));
            } else if !r.lock.on() {
                // Turned off from a terminal while the question was up: there is no PIN to give.
                v.closed = Some((String::new(), l.text("pin_off").to_string()));
            } else if let Some(left) = r.lock.wait_left(Now::system()) {
                v.closed = Some((minutes(left), l.text("pin_wait").to_string()));
            }
            v
        };
        self.screen.set_pin(&view);
    }

    /// A key of the pad.
    pub(super) fn pin_key(&self, k: &str) {
        self.render_pin();
        let full = {
            let mut r = self.room_lock.borrow_mut();
            let Some(pad) = r.pad else { return };
            // It just appeared by itself: a tap meant for what was there before.
            if matches!(pad, Pad::Ask(_) | Pad::Browser) && r.pad_since.elapsed() < ASK_READY_AFTER
            {
                return;
            }
            r.key_at = Instant::now();
            match k {
                "cancel" => {
                    r.typed.clear();
                    drop(r);
                    self.pin_cancelled(pad);
                    return;
                }
                "delete" => {
                    r.typed.pop();
                }
                d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                    r.wrong = None;
                    r.differs = false;
                    r.typed.push_str(d);
                }
                _ => return,
            }
            (r.typed.len() >= PIN_LEN).then(|| (pad, std::mem::take(&mut r.typed)))
        };
        match full {
            Some((Pad::New, pin)) => self.new_pin_typed(pin),
            Some((pad, pin)) => self.pin_typed(pad, &pin),
            None => {}
        }
        self.render_pin();
    }

    fn pin_typed(&self, pad: Pad, pin: &str) {
        self.reload_room_lock();
        let got = {
            let mut r = self.room_lock.borrow_mut();
            let got = r.lock.check(pin, Now::system());
            r.wrong = match got {
                Check::Wrong { left } => Some(left),
                _ => None,
            };
            got
        };
        match got {
            Check::Right => {
                log::info!(event = "room_lock", right = true; "room lock: the right PIN");
                match pad {
                    Pad::Ask(id) => {
                        let id = self.house.borrow_mut().pin_answer(id, self.now());
                        if let Some(id) = id {
                            self.send(UiEvent::PinAnswer(id));
                        }
                        self.render_house();
                    }
                    Pad::Browser => {
                        self.screen.set_dialog("");
                        self.panel_let_in();
                    }
                    Pad::Door => {
                        let w = self.room_lock.borrow_mut().wanted.take();
                        if let Some(w) = w {
                            self.pass(w, Via::Pin);
                        }
                    }
                    Pad::New => {}
                }
            }
            Check::Off if pad == Pad::Door => {
                let w = self.room_lock.borrow_mut().wanted.take();
                if let Some(w) = w {
                    self.pass(w, Via::Screen);
                }
            }
            Check::Off => {}
            Check::Wrong { .. } | Check::Wait(_) | Check::Broken => self.send(UiEvent::Failed),
        }
    }

    fn pin_cancelled(&self, pad: Pad) {
        match pad {
            Pad::Ask(_) => self.house_answered(false),
            Pad::Browser => {
                self.screen.set_dialog("");
                self.panel_answered(false);
            }
            Pad::Door => self.close_door(),
            Pad::New => {
                self.room_lock.borrow_mut().step = Step::Idle;
                self.refresh_room_lock();
            }
        }
        self.render_pin();
    }

    // ---- Settings → Only its own room ----------------------------------------------------------

    /// Whether the voice reaches the house only through the brain, now (`ha/setup/seal.rs`), the
    /// one place where the page asks it; `repair`: after having made it so. The answer comes on
    /// the receiver when it comes; one whose sender is gone (no setup here, its thread ended)
    /// means that nobody can tell, so not sealed.
    fn seal_from_setup(&self, repair: bool) -> Receiver<Seal> {
        match self.ha_setup.borrow().as_ref() {
            Some(s) if repair => s.repair_seal(),
            Some(s) => s.check_seal(),
            None => channel().1,
        }
    }

    /// The setup is asked ([`Ui::seal_from_setup`]): when the page opens, for its "Repair", and
    /// once the mode is on.
    fn ask_seal(&self, repair: bool) {
        let from = self.seal_from_setup(repair);
        {
            let mut r = self.room_lock.borrow_mut();
            r.seal = None;
            r.seal_from = Some(from);
        }
        self.poll_seal();
    }

    /// Its answer, if it has come.
    fn poll_seal(&self) {
        {
            let mut r = self.room_lock.borrow_mut();
            let seal = match r.seal_from.as_ref().map(Receiver::try_recv) {
                None | Some(Err(TryRecvError::Empty)) => return,
                Some(Ok(s)) => s,
                Some(Err(TryRecvError::Disconnected)) => Seal::default(),
            };
            r.seal_from = None;
            r.seal = Some(seal);
        }
        self.refresh_room_lock();
    }

    pub(super) fn room_lock_opened(&self) {
        {
            let mut r = self.room_lock.borrow_mut();
            r.step = Step::Idle;
            r.differs = false;
            r.not_saved = false;
        }
        self.ask_seal(false);
        self.ask_room_here();
    }

    fn ask_room_here(&self) {
        self.room_lock.borrow_mut().here = match &self.brain {
            Some(b) => {
                b.send(brain_link::room_lock_here());
                Here::Asking
            }
            None => Here::NoBrain,
        };
        self.refresh_room_lock();
    }

    /// The page and its Settings row, as they are.
    pub(super) fn refresh_room_lock(&self) {
        if let Some(d) = &self.opts.demo {
            // The pictures of the page are demo_room_lock's; the others have only its row.
            if d.room_lock.is_empty() {
                self.screen.set_room_lock_page(&RoomLockView {
                    view: "off",
                    summary: self.locale.borrow().text("panel_access_off").to_string(),
                    ..Default::default()
                });
            }
            return;
        }
        let v = {
            let r = self.room_lock.borrow();
            let l = self.locale.borrow();
            let name = &self.character.name;
            // What is missing for the voice, the first thing first; the rest at the next check.
            let gap = r.seal.as_ref().and_then(|s| s.gaps().first());
            let gap = gap.map(|g| word(&l, g.key(), name));
            let on = r.lock.on();
            let held = r.lock.room().map(|(_, n)| n.to_string());
            let mut v = RoomLockView {
                view: match r.step {
                    Step::First => "new",
                    Step::Again(_) => "again",
                    Step::Idle if on => "on",
                    Step::Idle => "off",
                },
                summary: match &held {
                    Some(room) => room.clone(),
                    None if on => "—".into(),
                    None => l.text("panel_access_off").to_string(),
                },
                pin_title: l
                    .text(if matches!(r.step, Step::Again(_)) {
                        "pin_again"
                    } else {
                        "pin_new"
                    })
                    .to_string(),
                trouble_bad: true,
                ..Default::default()
            };
            if on {
                v.room = held.unwrap_or_else(|| "—".into());
                if let Some(why) = gap {
                    v.trouble = why;
                    v.can_repair = true;
                } else if r.seal_from.is_some() {
                    v.trouble = l.text("ha_checking").to_string();
                    v.trouble_bad = false;
                } else if !r.held() {
                    v.trouble = word(&l, "room_lock_not_told", name);
                    v.trouble_bad = false;
                }
            } else {
                v.room = match &r.here {
                    Here::Room(_, n) => n.clone(),
                    Here::Asking => l.text("ha_checking").to_string(),
                    _ => "—".into(),
                };
                let room = matches!(r.here, Here::Room(..));
                v.can_turn_on = room && r.seal.as_ref().is_some_and(Seal::is_sealed);
                v.can_repair = room && gap.is_some();
                v.trouble_bad = !(room && r.seal.is_none());
                v.trouble = match (&r.here, gap) {
                    (Here::None, _) => word(&l, "room_lock_no_room", name),
                    (Here::Unknown, _) => word(&l, "room_lock_unknown", name),
                    (Here::NoBrain, _) => word(&l, "room_lock_no_brain", name),
                    (Here::OldBrain, _) => word(&l, "room_lock_old_brain", name),
                    (Here::Room(..), Some(why)) => why,
                    (Here::Room(..), None) if r.seal.is_none() => l.text("ha_checking").to_string(),
                    _ if r.told.complained => word(&l, "room_lock_still_held", name),
                    _ => String::new(),
                };
                v.can_retry = matches!(
                    r.here,
                    Here::None | Here::Unknown | Here::NoBrain | Here::OldBrain
                );
            }
            if r.not_saved {
                v.trouble = word(&l, "room_lock_not_saved", name);
                v.trouble_bad = true;
            }
            v
        };
        self.screen.set_room_lock_page(&v);
    }

    /// A button of the page.
    pub(super) fn room_lock_action(&self, what: &str) {
        // Only from the page itself, and only while it may be seen.
        if self.screen.get_page() != PAGE || !self.page_allowed(PAGE) {
            return;
        }
        let on = self.room_locked();
        self.room_lock.borrow_mut().not_saved = false;
        match what {
            "on" if !on => {
                self.drop_pad(Pad::New);
                let mut r = self.room_lock.borrow_mut();
                let sealed = r.seal.as_ref().is_some_and(Seal::is_sealed);
                if sealed && matches!(r.here, Here::Room(..)) {
                    r.step = Step::First;
                }
            }
            // What would keep the parents out, or let anyone in: the PIN again, not only the page.
            "change" if on => self.ask_pin(Wanted::ChangePin),
            "off" if on => self.ask_pin(Wanted::TurnOff),
            "repair" => self.ask_seal(true),
            "check" if !on => {
                self.ask_seal(false);
                self.ask_room_here();
            }
            _ => {}
        }
        self.refresh_room_lock();
        self.render_pin();
    }

    fn turn_off(&self) {
        if self.room_locked() {
            let r = self.room_lock.borrow_mut().lock.disable();
            match r {
                Ok(()) => {
                    log::info!(event = "room_lock", on = false; "room lock: off");
                    self.room_lock.borrow_mut().view_pass = None;
                    self.tell_brain();
                    self.show_room_lock();
                    self.ask_room_here();
                }
                Err(e) => {
                    log::error!(event = "room_lock"; "room lock: still on: {e}");
                    self.room_lock.borrow_mut().not_saved = true;
                }
            }
        }
        self.refresh_room_lock();
    }

    fn new_pin_typed(&self, pin: String) {
        let was_on = self.room_locked();
        let saved = {
            let mut r = self.room_lock.borrow_mut();
            match std::mem::take(&mut r.step) {
                Step::Again(first) if first == pin => {
                    let done = match (&r.here, r.lock.on()) {
                        (_, true) => Some(r.lock.change_pin(&pin, &mut system_random)),
                        (Here::Room(area, room), false) => {
                            let (area, room) = (area.clone(), room.clone());
                            Some(r.lock.enable(&area, &room, &pin, &mut system_random))
                        }
                        // The room went away while the PIN was typed: nothing to hold it to.
                        _ => None,
                    };
                    r.not_saved = matches!(done, Some(Err(_)));
                    if let Some(Err(e)) = &done {
                        log::error!(event = "room_lock"; "room lock: not saved: {e}");
                    }
                    matches!(done, Some(Ok(())))
                }
                Step::Again(_) => {
                    r.differs = true;
                    r.step = Step::First;
                    false
                }
                _ => {
                    r.step = Step::Again(pin);
                    false
                }
            }
        };
        if saved {
            log::info!(event = "room_lock", on = true; "room lock: on, with a new PIN");
            self.send(UiEvent::Success);
            // Whoever typed it is on its page: it stays open as after the PIN.
            self.unlock();
            self.tell_brain();
            if !was_on {
                self.ask_seal(false);
            }
        }
        self.refresh_room_lock();
    }

    // ---- The brain ---------------------------------------------------------------------------

    /// The core is told whether the brain holds the device to its room ([`LockUi::held`]): after
    /// every change of the two.
    pub(super) fn tell_core(&self) {
        let held = self.room_lock.borrow().held();
        self.presence.borrow().set_held(held);
    }

    /// The brain is told the room it is to hold the device to (or none), once until it changes.
    fn tell_brain(&self) {
        self.tell_core();
        let Some(b) = &self.brain else { return };
        let mut r = self.room_lock.borrow_mut();
        let want = r.wanted_room();
        if let Some(room) = r.told.next(want) {
            b.send(brain_link::room_lock_set(room.as_deref()));
        }
    }

    /// A new connection to the brain, or none any more: told again, whatever it knew.
    pub(super) fn room_lock_brain(&self, present: bool) {
        self.room_lock.borrow_mut().told.connected(present);
        if present {
            self.reload_room_lock();
        }
        self.tell_brain();
        self.refresh_room_lock();
    }

    /// The brain's answer to `room_lock.*` (None: it did not answer).
    pub(super) fn room_lock_reply(&self, cmd: &str, answer: Option<&Value>) {
        match cmd {
            "room_lock.set" => {
                if self.room_lock.borrow_mut().told.answered(answer) {
                    log::warn!(event = "room_lock"; "room lock: the brain has not taken the room: {}", answer.map_or("no answer".into(), |a| a["error"].to_string()));
                }
                self.tell_core();
            }
            "room_lock.here" => {
                let here = match answer {
                    None => Here::NoBrain,
                    Some(a) if brain_link::unknown_command(a) => Here::OldBrain,
                    Some(a) => match brain_link::room_of(a) {
                        Some((area, room)) => Here::Room(area, room),
                        None if brain_link::no_area(a) => Here::None,
                        None => Here::Unknown,
                    },
                };
                self.room_lock.borrow_mut().here = here;
            }
            _ => return,
        }
        self.refresh_room_lock();
    }

    // ---- The time ----------------------------------------------------------------------------

    /// The file as it is on disk: removed from a terminal, the mode is off at once.
    fn reload_room_lock(&self) {
        let changed = self.room_lock.borrow_mut().lock.reload(Now::system());
        if changed {
            let on = self.room_locked();
            log::info!(event = "room_lock", on = on; "room lock: the file changed: {}", if on { "on" } else { "off" });
            self.show_room_lock();
            self.tell_brain();
            if on {
                self.lock_all("the file changed");
            }
        }
    }

    /// How long the pages stay open without a touch: longer while the work is not on this screen
    /// (Home Assistant linked from a phone, the setup repairing it), as their own way home.
    fn unlock_idle(&self, touched: Option<Instant>, now: Instant) -> Duration {
        let elsewhere = match self.screen.get_page().as_str() {
            "setup" => true,
            "ha" | "ha-pick" => self.ha_page_waits(touched, now),
            _ => false,
        };
        if elsewhere { PAGE_HOLD } else { UNLOCK_IDLE }
    }

    /// Every second.
    pub(super) fn tick_room_lock(&self, now: Instant, new_minute: bool) {
        let pad = self.pad_now().is_some();
        if new_minute || (pad && self.room_lock.borrow().lock.broken()) {
            self.reload_room_lock();
        }
        if new_minute {
            self.tell_brain();
        }
        self.poll_seal();
        let touched = self.desk.borrow().touched;
        let hold = self.unlock_idle(touched, now);
        // Nothing over the home: no conversation, no ringing timer, no reminder.
        let at_home = matches!(self.view.get(), Phase::Home | Phase::Offline) && !self.noticing();
        let (idle, pad_idle, waited) = {
            let mut r = self.room_lock.borrow_mut();
            // Hidden by a long answer or a ringing timer, it comes back: the pass waits for it.
            if r.view_pass
                .is_some_and(|t| now.saturating_duration_since(t) >= VIEW_OPENS)
                && !crate::ui::webview::visible()
                && !crate::ui::webview::coming_back()
            {
                r.view_pass = None;
            }
            let since = r.unlocked.max(r.view_pass);
            let idle = since.is_some_and(|s| {
                now.saturating_duration_since(touched.map_or(s, |t| t.max(s))) >= hold
            });
            let pad_idle = now.saturating_duration_since(r.key_at) >= PAD_IDLE;
            r.view_waits.take_if(|(_, t)| t.elapsed() >= VIEW_WAITS);
            (idle, pad_idle, r.view_waits.is_some())
        };
        if crate::ui::backlight::screen_off() {
            self.lock_away("the screen is off");
        } else if idle {
            self.lock_all("nobody touched it");
        }
        if pad_idle && self.screen.get_dialog() == "pin" {
            self.close_door();
        }
        if waited && at_home && self.screen.get_dialog().is_empty() {
            let v = self.room_lock.borrow_mut().view_waits.take();
            if let Some((v, _)) = v {
                self.ask_pin(Wanted::Show(v));
            }
        }
        // One that closed without a key too (its page left, its request run out).
        if pad || self.room_lock.borrow().pad.is_some() {
            self.render_pin();
        }
    }

    /// The pictures (`--state pin-*`, `room-lock*`, `house-ask-pin`, `panel-ask-pin`).
    pub(super) fn demo_room_lock(&self, which: &str) {
        let l = self.locale.borrow();
        let name = &self.character.name;
        let mut pin = PinView {
            dots: 2,
            message: l.text("pin_hint").to_string(),
            ..Default::default()
        };
        let mut page = RoomLockView {
            view: "off",
            room: l.sample("room_lock_room").to_string(),
            pin_title: l.text("pin_again").to_string(),
            trouble_bad: true,
            ..Default::default()
        };
        match which {
            "ask" => {
                self.screen.set_ask_needs_pin(true);
            }
            "browser" => self.screen.set_room_lock(false, true),
            "door" => {
                pin.dots = 0;
                pin.bad = true;
                pin.message = l.text("pin_wrong").replace("{n}", "3");
            }
            "wait" => {
                pin.closed = Some(("4:32".into(), l.text("pin_wait").to_string()));
            }
            "cancel" => {
                pin.why = cancel_why(&l, &[(String::new(), l.sample("later_blind").into())]);
            }
            "broken" => {
                let file = "/var/lib/home-companion/room-lock.json";
                pin.closed = Some((String::new(), broken_text(&l, file)));
            }
            "off" => page.can_turn_on = true,
            "no-room" => {
                page.room = "—".into();
                page.trouble = word(&l, "room_lock_no_room", name);
                page.can_retry = true;
            }
            "repair" => {
                page.trouble = word(&l, Gap::NoTools.key(), name);
                page.can_repair = true;
            }
            "on" => {
                page.view = "on";
                page.trouble = word(&l, "room_lock_not_told", name);
                page.trouble_bad = false;
            }
            "again" => {
                page.view = "again";
                pin.message.clear();
            }
            _ => {}
        }
        if matches!(which, "door" | "wait" | "broken" | "cancel") {
            self.screen.set_dialog("pin");
        }
        self.screen.set_pin(&pin);
        self.screen.set_room_lock_page(&page);
    }
}

/// The house behind the brain of the tests that have the brain itself.
#[cfg(test)]
#[path = "../../../../brain/tests/common/mod.rs"]
pub(super) mod house;

#[cfg(test)]
pub(super) mod tests {
    use super::super::remote_ui::{remote_dialog_allowed, remote_page, tests::slint_pages};
    use super::super::tests::{headless_demo, headless_ui, headless_ui_rx, headless_ui_with};
    use super::*;
    use crate::core::CoreEvent;
    use crate::ha::setup::{Setup, SetupCmd};
    use crate::room_lock::FILE;
    use crate::ui::sw::CompanionWindow;
    use crate::ui::webview::{Casa, WebCfg, WebOptions, visible};
    use serde_json::json;
    use std::path::{Path, PathBuf};

    type Screen = Rc<Ui<CompanionWindow>>;

    pub(in crate::ui::screen) fn turned_on(ui: &Screen) {
        ui.room_lock
            .borrow_mut()
            .lock
            .enable("kids_room", "Kids room", "2580", &mut system_random)
            .unwrap();
        ui.show_room_lock();
    }

    fn locked(name: &str) -> (Screen, PathBuf, Receiver<CoreEvent>) {
        let (ui, dir, rx) = headless_ui_rx(name);
        ui.end_loading();
        turned_on(&ui);
        (ui, dir, rx)
    }

    fn done(dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    pub(in crate::ui::screen) fn type_pin(ui: &Screen, pin: &str) {
        // The pads that open by themselves take nothing for a moment.
        ui.render_pin();
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        ui.room_lock.borrow_mut().pad_since = long_ago;
        for d in pin.chars() {
            ui.screen.invoke_pin_key(d.to_string().into());
        }
    }

    /// A finger opens `page`, as the layout does it: the page changes, then Rust hears of it.
    pub(in crate::ui::screen) fn open(ui: &Screen, page: &str) {
        ui.screen.set_page(page.into());
        ui.on_page(page);
    }

    pub(in crate::ui::screen) fn sent(rx: &Receiver<CoreEvent>) -> Vec<UiEvent> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    /// The setup's thread, by hand: what the page asks it comes here ([`answered`]).
    fn with_setup(ui: &Screen) -> Receiver<SetupCmd> {
        let (setup, cmds, _events) = Setup::by_hand();
        ui.set_ha_setup(setup);
        cmds
    }

    /// The setup answers what the page asked: the check, or the repair; `gaps`: what is missing.
    fn answered(ui: &Screen, cmds: &Receiver<SetupCmd>, repair: bool, gaps: &[Gap]) {
        let to = cmds.try_iter().find_map(|c| match c {
            SetupCmd::CheckSeal(to) if !repair => Some(to),
            SetupCmd::RepairSeal(to) if repair => Some(to),
            _ => None,
        });
        let to = to.expect("the page asked for it");
        to.0.send(Seal::of(gaps.to_vec())).unwrap();
        ui.tick_room_lock(Instant::now(), false);
    }

    fn protected() -> impl Iterator<Item = &'static str> {
        LOCK_PAGES.iter().filter(|(_, free)| !free).map(|(p, _)| *p)
    }

    #[test]
    fn every_page_and_dialog_is_classified() {
        let pages = slint_pages();
        let missing: Vec<_> = pages
            .iter()
            .filter(|p| !LOCK_PAGES.iter().any(|(q, _)| q == p))
            .collect();
        assert!(
            missing.is_empty(),
            "pages not classified in LOCK_PAGES (free with the device held to its room, or behind the PIN?): {missing:?}"
        );
        for (p, _) in LOCK_PAGES {
            assert!(pages.contains(*p), "no such page any more: {p}");
        }
        // One nobody thought of asks for the PIN.
        assert!(!page_free("a-page-added-later"));
        let src = include_str!("../../../../spike-ui/ui/companion.slint");
        for pat in ["dialog == \"", "dialog = \""] {
            for (i, _) in src.match_indices(pat) {
                let name = src[i + pat.len()..].split('"').next().unwrap();
                assert!(
                    LOCK_DIALOGS.iter().any(|(d, _)| *d == name),
                    "dialog not classified in LOCK_DIALOGS: {name}"
                );
            }
        }
    }

    /// The pad and its page are for a finger on the device, never for a browser.
    #[test]
    fn the_remote_screen_never_has_the_pad() {
        assert!(!remote_dialog_allowed("pin"));
        assert!(!remote_dialog_allowed("panel-ask"));
        assert_eq!(remote_page(PAGE), Some("code"));
    }

    #[test]
    fn no_page_behind_the_pin_is_drawn_or_started_before_it() {
        let (ui, dir, _rx) = locked("lock-pages");
        let w = &ui.screen;
        let (setup, cmds, _events) = Setup::by_hand();
        ui.set_ha_setup(setup);
        ui.ha_linked.set(true);
        let _ = cmds.try_iter().count();
        for from in ["home", "altro", "board"] {
            open(&ui, from);
            assert_eq!(w.get_desk_page(), from);
            for page in protected() {
                w.set_page(page.into());
                assert_eq!(w.get_desk_page(), "", "{page} drawn before the PIN");
                ui.on_page(page);
                assert_eq!((w.get_page(), w.get_dialog()), (from.into(), "pin".into()));
                assert!(ui.link.borrow().is_none() && ui.find.borrow().is_none());
                assert!(!ui.update_timer.running(), "{page}");
                assert_eq!(cmds.try_iter().count(), 0, "{page} started something");
                w.invoke_pin_key("cancel".into());
                assert_eq!((w.get_page(), w.get_dialog()), (from.into(), "".into()));
            }
        }
        // Under a mirrored screen neither.
        w.set_page("settings".into());
        w.set_page("mirror".into());
        assert_ne!(w.get_desk_page(), "settings");
        for (page, _) in LOCK_PAGES.iter().filter(|(_, free)| *free) {
            open(&ui, page);
            assert_eq!(w.get_dialog(), "", "{page} is free");
        }
        done(&dir);
    }

    #[test]
    fn with_the_mode_off_nothing_asks() {
        let (ui, dir) = headless_ui("lock-off");
        ui.end_loading();
        for page in ["settings", "chat", "ha", PAGE] {
            open(&ui, page);
            assert_eq!(ui.screen.get_page(), page);
            assert_eq!(ui.screen.get_desk_page(), page);
            assert_eq!(ui.screen.get_dialog(), "");
        }
        assert!(ui.view_may_open());
        assert!(!dir.join(FILE).exists());
        done(&dir);
    }

    #[test]
    fn the_pin_opens_the_pages_until_the_home_the_time_or_the_screen_off() {
        let (ui, dir, _rx) = locked("lock-open");
        let w = &ui.screen;
        let enter = || {
            open(&ui, "altro");
            open(&ui, "settings");
            type_pin(&ui, "2580");
            assert_eq!(
                (w.get_page(), w.get_dialog()),
                ("settings".into(), "".into())
            );
            assert_eq!(w.get_desk_page(), "settings");
            // Open too: every page behind the PIN, without another one.
            open(&ui, "language");
            assert_eq!(w.get_page(), "language");
        };
        enter();
        open(&ui, "home");
        open(&ui, "settings");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        w.invoke_pin_key("cancel".into());

        // Two minutes without a touch: home, and a dialog of those pages goes too.
        enter();
        open(&ui, "settings");
        w.set_dialog("suspend".into());
        let now = Instant::now();
        ui.tick_room_lock(now + UNLOCK_IDLE - Duration::from_secs(1), false);
        assert_eq!(w.get_page(), "settings");
        ui.tick_room_lock(now + UNLOCK_IDLE + Duration::from_secs(1), false);
        assert_eq!((w.get_page(), w.get_dialog()), ("home".into(), "".into()));
        assert!(!ui.page_allowed("settings"));

        // The screen off, or a phone mirrored: nothing to come back to.
        enter();
        ui.lock_away("the screen is off");
        assert_eq!(w.get_page(), "home");
        enter();
        ui.set_mirror(Some(crate::core::MirrorInfo {
            source: "Phone".into(),
            width: 1280,
            height: 800,
        }));
        assert!(!ui.page_allowed("settings"));
        ui.set_mirror(None);
        ui.on_page(&w.get_page());
        assert_eq!((w.get_page(), w.get_dialog()), ("home".into(), "".into()));
        done(&dir);
    }

    /// The conversations and the widget go back to More, not to the home: free, so it locks too,
    /// and whoever finds the screen there is asked again.
    #[test]
    fn a_free_page_locks_the_ones_behind_the_pin() {
        let (ui, dir, _rx) = locked("lock-back");
        let w = &ui.screen;
        for page in ["chat", "widgets"] {
            open(&ui, "altro");
            open(&ui, page);
            type_pin(&ui, "2580");
            assert_eq!(w.get_page(), page);
            open(&ui, "altro");
            assert_eq!((w.get_page(), w.get_dialog()), ("altro".into(), "".into()));
            open(&ui, "settings");
            assert_eq!(
                (w.get_page(), w.get_dialog()),
                ("altro".into(), "pin".into()),
                "after {page}"
            );
            w.invoke_pin_key("cancel".into());
        }
        done(&dir);
    }

    #[test]
    fn wrong_pins_then_a_wait_and_the_pad_left_alone_closes() {
        let (ui, dir, rx) = locked("lock-wrong");
        let w = &ui.screen;
        open(&ui, "settings");
        w.invoke_pin_key("1".into());
        w.invoke_pin_key("2".into());
        assert_eq!(w.get_pin_dots(), 2);
        w.invoke_pin_key("delete".into());
        assert_eq!(w.get_pin_dots(), 1);
        w.invoke_pin_key("delete".into());
        for left in [4, 3, 2, 1] {
            type_pin(&ui, "0000");
            assert_eq!(w.get_pin_dots(), 0);
            assert!(w.get_pin_message_bad());
            assert!(w.get_pin_message().contains(&left.to_string()));
        }
        assert!(!w.get_pin_closed());
        let _ = rx.try_iter().count();
        type_pin(&ui, "0000");
        assert!(w.get_pin_closed());
        assert!(["1:00", "0:59"].contains(&w.get_pin_closed_big().as_str()));
        assert!(matches!(sent(&rx)[..], [UiEvent::Failed]));
        // The right one now: not looked at.
        type_pin(&ui, "2580");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        // Another door, another start of the body: the same wait.
        w.invoke_pin_key("cancel".into());
        open(&ui, "chat");
        assert!(w.get_pin_closed());
        assert!(
            RoomLock::load(&dir, Now::system())
                .wait_left(Now::system())
                .is_some()
        );
        ui.tick_room_lock(Instant::now() + PAD_IDLE, false);
        assert_eq!(w.get_dialog(), "");
        done(&dir);
    }

    /// "Repair" on the home's card starts the setup before its page: the PIN comes before both.
    #[test]
    fn the_repair_from_the_home_waits_for_the_pin() {
        let (ui, dir, _rx) = locked("lock-repair");
        let w = &ui.screen;
        let (setup, cmds, _events) = Setup::by_hand();
        ui.set_ha_setup(setup);
        ui.ha_linked.set(true);
        let _ = cmds.try_iter().count();
        w.invoke_ha_fix();
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        assert_eq!(cmds.try_iter().count(), 0);
        type_pin(&ui, "2580");
        assert_eq!(w.get_page(), "ha");
        assert!(cmds.try_iter().any(|c| c == SetupCmd::Repair));
        // The Home Assistant button with something to fix goes the same way.
        open(&ui, "home");
        ui.link_state.set(super::super::ha_ui::Link::Away);
        let _ = cmds.try_iter().count();
        w.invoke_home_assistant_clicked();
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        assert_eq!(cmds.try_iter().count(), 0);
        done(&dir);
    }

    #[test]
    fn the_view_of_home_assistant_waits_for_the_pin_and_locks_when_it_closes() {
        let (ui, dir, _rx) = locked("lock-view");
        let w = &ui.screen;
        assert!(!ui.view_may_open());
        assert_eq!(w.get_dialog(), "pin");
        type_pin(&ui, "2580");
        assert!(ui.view_allowed());
        // The pages stay shut behind it.
        assert!(!ui.page_allowed("settings"));
        ui.view_closed();
        assert!(!ui.view_allowed());

        // Asked by voice: the pad once the conversation is over, and not a minute later.
        ui.view_by_voice(View::Path("/lovelace/0".into()));
        assert_eq!(w.get_dialog(), "");
        ui.view.set(Phase::Speaking);
        ui.tick_room_lock(Instant::now(), false);
        assert_eq!(w.get_dialog(), "");
        ui.view.set(Phase::Home);
        ui.tick_room_lock(Instant::now(), false);
        assert_eq!(w.get_dialog(), "pin");
        assert!(!ui.view_allowed());
        w.invoke_pin_key("cancel".into());
        ui.tick_room_lock(Instant::now(), false);
        assert_eq!(w.get_dialog(), "");

        // From a page that is open the view opens, and stays when the home locks the pages.
        open(&ui, "settings");
        type_pin(&ui, "2580");
        assert!(ui.view_may_open());
        open(&ui, "home");
        assert!(ui.view_allowed() && !ui.page_allowed("settings"));
        ui.tick_room_lock(Instant::now() + UNLOCK_IDLE + Duration::from_secs(1), false);
        assert!(!ui.view_allowed());
        done(&dir);
    }

    #[test]
    fn a_browser_comes_in_with_the_pin_and_the_qr_code_only_from_its_page() {
        let (ui, dir, _rx) = locked("lock-browser");
        let w = &ui.screen;
        ui.panel.borrow_mut().on = true;
        let ask = || {
            ui.panel_sessions.borrow_mut().skip_pause();
            ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
                "agent": {"browser": "Chrome", "os": "macOS"}}))
        };
        let status = |r: &Value| {
            ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["status"].clone()
        };
        let r = ask();
        assert_eq!(w.get_dialog(), "panel-ask");
        assert!(w.get_panel_ask_pin());
        // Just appeared: a key meant for what was there before.
        w.invoke_pin_key("cancel".into());
        assert_eq!(w.get_dialog(), "panel-ask");
        // The plain Allow is no answer.
        w.invoke_panel_answered(true);
        assert_eq!(status(&r), "waiting");
        type_pin(&ui, "0000");
        assert_eq!(status(&r), "waiting");
        type_pin(&ui, "2580");
        assert_eq!(status(&r), "allowed");
        assert_eq!(w.get_dialog(), "");
        assert!(!ui.page_allowed("settings"), "the PIN was for the browser");
        let r = ask();
        type_pin(&ui, "");
        w.invoke_pin_key("cancel".into());
        assert_eq!(status(&r), "refused");

        // The QR code's ticket: none while its page waits for the PIN, dead once it locks.
        let ticket = || ui.panel.borrow().ticket_shown.clone();
        w.set_page("panel".into());
        ui.tick_panel();
        ui.refresh_panel();
        assert_eq!(ticket(), None);
        ui.on_page("panel");
        type_pin(&ui, "2580");
        ui.refresh_panel();
        let t = ticket().expect("the page is open");
        ui.lock_away("the screen is off");
        let q = ui.panel_call(&json!({"op": "pair.qr", "ticket": t, "peer": "192.0.2.40"}));
        assert_eq!(q["ok"], false, "{q}");
        done(&dir);
    }

    #[test]
    fn a_question_with_the_pin_takes_only_the_pin() {
        let (ui, dir, rx) = locked("lock-ask");
        let w = &ui.screen;
        let ask = |id: i64| {
            ui.house.borrow_mut().confirm(
                id,
                "Turn off the kitchen light?".into(),
                vec!["Kitchen light".into()],
                super::super::now_unix() as i64 + 60,
                true,
                ui.now(),
            );
            ui.render_house();
        };
        ask(42);
        assert!(w.get_ask_needs_pin());
        assert!(
            sent(&rx)
                .iter()
                .any(|e| matches!(e, UiEvent::PinQuestion(42, _)))
        );
        w.invoke_ask_answered(true);
        assert!(!w.get_ask_working());
        type_pin(&ui, "0000");
        assert!(
            !sent(&rx)
                .iter()
                .any(|e| matches!(e, UiEvent::PinAnswer(_) | UiEvent::QuestionAnswer { .. }))
        );
        type_pin(&ui, "2580");
        assert!(w.get_ask_working());
        assert!(
            sent(&rx)
                .iter()
                .any(|e| matches!(e, UiEvent::PinAnswer(42)))
        );
        assert!(!ui.page_allowed("settings"), "the PIN was for the question");
        assert_eq!(Via::Pin.as_str(), "pin");
        // Another one: Cancel is its No, and digits typed for one are not another's.
        ask(43);
        type_pin(&ui, "25");
        ask(44);
        type_pin(&ui, "80");
        assert_eq!(w.get_pin_dots(), 2);
        w.invoke_pin_key("cancel".into());
        assert!(
            sent(&rx)
                .iter()
                .any(|e| matches!(e, UiEvent::QuestionAnswer { id: 44, yes: false }))
        );
        // A question that needs none has its Yes and No.
        ui.house
            .borrow_mut()
            .confirm(45, "Close?".into(), vec![], i64::MAX, false, ui.now());
        ui.render_house();
        assert!(!w.get_ask_needs_pin());
        w.invoke_ask_answered(true);
        assert!(w.get_ask_working());
        done(&dir);
    }

    #[test]
    fn the_file_removed_opens_and_an_unreadable_one_says_so() {
        let (ui, dir, _rx) = locked("lock-file");
        let w = &ui.screen;
        std::fs::write(dir.join(FILE), "{").unwrap();
        open(&ui, "settings");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        assert!(w.get_pin_closed());
        assert!(w.get_pin_closed_text().contains(FILE));
        type_pin(&ui, "2580");
        assert!(!ui.page_allowed("settings"));
        // Reset from a terminal while the pad waits.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        ui.tick_room_lock(Instant::now(), false);
        assert!(!ui.room_locked());
        w.invoke_pin_key("cancel".into());
        open(&ui, "settings");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("settings".into(), "".into())
        );
        done(&dir);
    }

    /// The device's own page after a restart: neither asked for nor opened.
    #[test]
    fn what_the_device_opens_by_itself_stays_shut() {
        let (ui, dir, _rx) = locked("lock-start");
        assert_eq!(ui.first_page(), None);
        let s = ui.settings.as_ref().unwrap();
        s.save_ha_resume(true);
        let (setup, _cmds, _events) = Setup::by_hand();
        ui.set_ha_setup(setup);
        ui.ha_linked.set(true);
        ui.resume_ha();
        assert_eq!(ui.screen.get_page(), "home");
        assert_eq!(ui.screen.get_dialog(), "");
        done(&dir);
    }

    /// What the update service says, written `ago` seconds ago.
    fn installing(dir: &Path, phase: &str, ago: i64) {
        let now = std::time::SystemTime::now();
        let now = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let version = env!("CARGO_PKG_VERSION");
        std::fs::write(
            crate::update::dir(dir).join("status"),
            format!(
                "phase={phase}\nversion={version}\nleft=38\nat={}\n",
                now - ago
            ),
        )
        .unwrap();
    }

    fn updated(name: &str, lock: bool) -> (Screen, PathBuf, Receiver<CoreEvent>) {
        let (ui, dir, rx) = headless_ui_with(name, true, |d| {
            std::fs::create_dir_all(crate::update::dir(d)).unwrap()
        });
        ui.end_loading();
        if lock {
            turned_on(&ui);
        }
        (ui, dir, rx)
    }

    /// Back from an update's restart: the steps to look at, no pad, and no way past the lock; at
    /// the end how it went, over the home.
    #[test]
    fn an_update_goes_on_in_sight_and_the_lock_holds() {
        use slint::Model;
        let (ui, dir, _rx) = updated("lock-update", true);
        let w = &ui.screen;
        for phase in ["installing", "waiting"] {
            open(&ui, "home");
            installing(&dir, phase, 1);
            ui.back_after_update();
            assert_eq!(w.get_page(), "updating", "{phase}");
            assert_eq!(w.get_desk_page(), "updating", "drawn");
            assert_eq!(w.get_dialog(), "", "no pad");
            assert_eq!(w.get_update_steps().row_count(), 5);
            assert!(w.get_update_state().contains(env!("CARGO_PKG_VERSION")));
        }
        assert!(ui.room_locked() && !ui.page_allowed("update"));
        // Left alone it stays, and lets nothing else through.
        ui.desk.borrow_mut().touched = Instant::now().checked_sub(Duration::from_secs(3600));
        ui.tick_clock();
        assert_eq!(w.get_page(), "updating");
        for page in ["update", "settings"] {
            open(&ui, page);
            assert_eq!(
                (w.get_page(), w.get_dialog()),
                ("updating".into(), "pin".into()),
                "{page}"
            );
            w.invoke_pin_key("cancel".into());
        }
        // The service's last word.
        installing(&dir, "done", 0);
        ui.watch_update();
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "update-result".into())
        );
        assert!(ui.room_locked());
        w.invoke_update_result_seen();
        w.set_dialog("".into());
        // Over: the page is not there for anybody, and the real one asks for the PIN.
        open(&ui, "updating");
        assert_eq!((w.get_page(), w.get_dialog()), ("home".into(), "".into()));
        open(&ui, "update");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("home".into(), "pin".into())
        );
        done(&dir);
    }

    /// A finger everywhere on `page`, which comes back when the arrow leaves it: how often the
    /// Updates page's commands were given, and how often the page was left.
    fn touched_all_over(ui: &Screen, page: &str) -> (u32, u32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let w = &ui.screen;
        let calls = Rc::new(std::cell::Cell::new(0));
        let n = calls.clone();
        w.on_update_check(move || n.set(n.get() + 1));
        let n = calls.clone();
        w.on_update_install_clicked(move || n.set(n.get() + 1));
        let n = calls.clone();
        w.on_update_prerelease_changed(move |_| n.set(n.get() + 1));
        let window = slint::ComponentHandle::window(w);
        let mut left = 0;
        for y in (20..790).step_by(20) {
            for x in (560..1270).step_by(30) {
                let position = slint::LogicalPosition::new(x as f32, y as f32);
                let button = PointerEventButton::Left;
                window.dispatch_event(WindowEvent::PointerPressed { position, button });
                window.dispatch_event(WindowEvent::PointerReleased { position, button });
                if w.get_page() != page {
                    left += 1;
                    let to = w.get_page();
                    assert!(
                        ["home", "settings"].contains(&to.as_str()),
                        "{to}: {x}, {y}"
                    );
                    w.set_page(page.into());
                }
                if w.get_dialog() == "update" {
                    calls.set(calls.get() + 1);
                }
                w.set_dialog("".into());
                w.set_control_open(false);
            }
        }
        (calls.get(), left)
    }

    /// Nothing on it does anything, not even where the arrow is on the other pages.
    #[test]
    fn an_update_in_sight_has_nothing_to_touch() {
        let (ui, dir, _rx) = updated("lock-update-touch", true);
        installing(&dir, "waiting", 1);
        ui.back_after_update();
        assert_eq!(touched_all_over(&ui, "updating"), (0, 0));
        assert!(!crate::update::requested(&dir) && ui.room_locked());
        done(&dir);
    }

    /// The same fingers on the Updates page do find its buttons and its arrow; not while the new
    /// version is put in.
    #[test]
    fn the_updates_page_has_something_to_touch() {
        let (ui, dir, _rx) = updated("update-touch", false);
        open(&ui, "update");
        let (calls, left) = touched_all_over(&ui, "update");
        assert!(calls > 0 && left > 0);
        installing(&dir, "installing", 1);
        ui.refresh_update();
        assert_eq!(touched_all_over(&ui, "update"), (0, 0));
        done(&dir);
    }

    /// A finger where the arrow is: the page it leads to, or the same one.
    fn arrow(ui: &Screen) -> String {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(576.0, 64.0);
        let button = PointerEventButton::Left;
        let window = slint::ComponentHandle::window(&ui.screen);
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        ui.screen.get_page().into()
    }

    /// The arrow goes while the new version is put in and checked, and is always back after:
    /// however it ended, and when the service has said nothing for ten minutes (two, of the check
    /// it writes every two seconds).
    #[test]
    fn the_arrow_goes_and_comes_back() {
        let (ui, dir, _rx) = updated("update-arrow", false);
        for (phase, ago, held) in [
            ("downloading", 1, false),
            ("checking", 1, false),
            ("installing", 1, true),
            ("installing", 590, true),
            ("installing", 601, false),
            ("waiting", 1, true),
            ("waiting", 110, true),
            ("waiting", 121, false),
            ("waiting", -3_600, false),
            ("done", 1, false),
            ("failed", 1, false),
            ("rolled-back", 1, false),
        ] {
            // Each from an install under way on the page, as its second goes by.
            installing(&dir, "installing", 1);
            open(&ui, "update");
            assert_eq!(arrow(&ui), "update");
            installing(&dir, phase, ago);
            ui.refresh_update();
            let to = if held { "update" } else { "settings" };
            assert_eq!(arrow(&ui), to, "{phase}, {ago} s ago");
        }
        // No status at all.
        installing(&dir, "installing", 1);
        open(&ui, "update");
        std::fs::remove_file(crate::update::dir(&dir).join("status")).unwrap();
        ui.refresh_update();
        assert_eq!(arrow(&ui), "settings");
        done(&dir);
    }

    /// A phone's mirroring starts: its page, over the one on screen.
    fn mirrored(ui: &Screen) {
        ui.set_mirror(Some(crate::ui::screen::MirrorInfo {
            source: "Phone".into(),
            width: 1280,
            height: 720,
        }));
        assert_eq!(ui.screen.get_page(), "mirror");
        ui.on_page("mirror");
    }

    /// Neither the control center, nor the remote's home, nor a phone's mirroring leads away; the
    /// voice does as ever.
    fn keeps_its_page(name: &str, lock: bool, page: &str) {
        use crate::panel::remote::Refusal;
        let (ui, dir, _rx) = updated(name, lock);
        let w = &ui.screen;
        installing(&dir, "installing", 1);
        ui.back_after_update();
        for tile in ["ha", "camera"] {
            w.set_control_open(true);
            w.invoke_control_tile(tile.into());
            assert_eq!((w.get_page(), w.get_dialog()), (page.into(), "".into()));
        }
        w.set_control_open(false);
        assert_eq!(ui.remote_home_now(), Err(Refusal::HomeHere));
        assert_eq!(w.get_page(), page);
        // The mirrored phone comes over it as ever; its Home button goes back to the install.
        mirrored(&ui);
        open(&ui, "home");
        assert_eq!((w.get_page(), w.get_dialog()), (page.into(), "".into()));
        ui.set_mirror(None);
        assert_eq!(w.get_page(), page);
        // Over: everything leads where it did.
        mirrored(&ui);
        installing(&dir, "waiting", 121);
        open(&ui, "home");
        assert_eq!(w.get_page(), "home");
        ui.set_mirror(None);
        open(&ui, "altro");
        assert_eq!(ui.remote_home_now(), Ok(()));
        assert_eq!(w.get_page(), "home");
        done(&dir);
    }

    #[test]
    fn an_update_under_way_keeps_its_page() {
        keeps_its_page("update-keeps", false, "update");
    }

    #[test]
    fn an_update_in_sight_keeps_its_page() {
        keeps_its_page("lock-update-keeps", true, "updating");
    }

    /// Who left the mirrored phone and the Updates page while it downloaded is not taken back there
    /// when the install starts, the phone still mirrored.
    #[test]
    fn an_update_left_under_the_mirror_does_not_call_back() {
        let (ui, dir, _rx) = updated("update-mirror-left", false);
        installing(&dir, "downloading", 1);
        open(&ui, "update");
        mirrored(&ui);
        for page in ["home", "timers"] {
            open(&ui, page);
            assert_eq!(ui.screen.get_page(), page);
        }
        installing(&dir, "installing", 1);
        open(&ui, "home");
        assert_eq!(ui.screen.get_page(), "home");
        done(&dir);
    }

    /// Opened with the PIN, the pages lock again (the screen off, nobody there): the install stays
    /// in sight, on the page that needs none.
    #[test]
    fn the_pages_lock_with_an_update_under_way() {
        let (ui, dir, _rx) = updated("lock-update-again", true);
        let w = &ui.screen;
        open(&ui, "settings");
        type_pin(&ui, "2580");
        installing(&dir, "downloading", 1);
        open(&ui, "update");
        assert_eq!(w.get_page(), "update");
        installing(&dir, "installing", 1);
        ui.refresh_update();
        ui.lock_away("screen off");
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("updating".into(), "".into())
        );
        assert!(ui.room_locked() && !ui.page_allowed("update"));
        assert_eq!(arrow(&ui), "updating");
        done(&dir);
    }

    /// A status an install left behind opens nothing, nor does one from a clock that went back.
    #[test]
    fn an_old_update_is_not_in_sight() {
        let (ui, dir, _rx) = updated("lock-update-old", true);
        let w = &ui.screen;
        let home = || assert_eq!((w.get_page(), w.get_dialog()), ("home".into(), "".into()));
        for (phase, ago) in [
            ("waiting", 121),
            ("installing", 601),
            ("installing", 86_400),
            ("waiting", -3_600),
            ("downloading", 1),
            ("done", 1),
            ("failed", 1),
        ] {
            installing(&dir, phase, ago);
            ui.back_after_update();
            home();
            assert!(!ui.update_to_watch());
        }
        // It grows old with the page open: the service died.
        installing(&dir, "waiting", 1);
        ui.back_after_update();
        assert_eq!(w.get_page(), "updating");
        installing(&dir, "waiting", 121);
        ui.watch_update();
        home();
        assert!(ui.room_locked());
        done(&dir);
    }

    /// Without the lock it is the Updates page as ever.
    #[test]
    fn an_update_without_the_lock_is_on_its_page() {
        let (ui, dir, _rx) = updated("no-lock-update", false);
        installing(&dir, "waiting", 1);
        ui.back_after_update();
        assert_eq!(ui.screen.get_page(), "update");
        assert_eq!(ui.screen.get_dialog(), "");
        done(&dir);
    }

    /// And with its pages open.
    #[test]
    fn an_update_after_the_pin_is_on_its_page() {
        let (ui, dir, _rx) = updated("pin-update", true);
        open(&ui, "settings");
        type_pin(&ui, "2580");
        installing(&dir, "waiting", 1);
        ui.back_after_update();
        assert_eq!(ui.screen.get_page(), "update");
        assert_eq!(ui.screen.get_dialog(), "");
        done(&dir);
    }

    #[test]
    fn turned_on_and_off_from_its_page() {
        let (ui, dir, _rx) = headless_ui_rx("lock-page");
        ui.end_loading();
        let w = &ui.screen;
        let cmds = with_setup(&ui);
        ui.room_lock_brain(true);
        open(&ui, PAGE);
        answered(&ui, &cmds, false, &[]);
        // Until the brain says the room, and without a brain, it cannot be turned on.
        assert!(!w.get_room_lock_can_turn_on());
        ui.room_lock_reply("room_lock.here", None);
        assert!(!w.get_room_lock_can_turn_on() && w.get_room_lock_can_retry());
        w.invoke_room_lock_action("on".into());
        assert_eq!(w.get_room_lock_view(), "off");
        ui.room_lock_reply(
            "room_lock.here",
            Some(&json!({"ok": false, "code": "no_area", "error": "none"})),
        );
        assert!(!w.get_room_lock_can_turn_on() && w.get_room_lock_can_retry());
        let no_room = w.get_room_lock_trouble();
        assert!(no_room.contains("Choose it"), "{no_room}");
        // Not known now is not a room to choose.
        ui.room_lock_reply(
            "room_lock.here",
            Some(&json!({"ok": false, "error": "Home Assistant is not configured"})),
        );
        assert!(!w.get_room_lock_can_turn_on() && w.get_room_lock_can_retry());
        let unknown = w.get_room_lock_trouble();
        assert!(!unknown.is_empty() && unknown != no_room, "{unknown}");
        ui.room_lock_reply(
            "room_lock.here",
            Some(&json!({"ok": false, "error": "unknown command room_lock.here"})),
        );
        assert!(!w.get_room_lock_can_turn_on());
        let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
        ui.room_lock_reply("room_lock.here", Some(&here));
        assert_eq!(w.get_room_lock_name(), "Kids room");
        assert!(w.get_room_lock_can_turn_on());

        // The PIN twice; two that differ start again, and leaving forgets the first.
        w.invoke_room_lock_action("on".into());
        assert_eq!(w.get_room_lock_view(), "new");
        type_pin(&ui, "2580");
        assert_eq!(w.get_room_lock_view(), "again");
        type_pin(&ui, "2581");
        assert_eq!(w.get_room_lock_view(), "new");
        assert!(w.get_pin_message_bad());
        assert!(!ui.room_locked());
        type_pin(&ui, "2580");
        open(&ui, "settings");
        open(&ui, PAGE);
        assert_eq!(w.get_room_lock_view(), "off");
        ui.room_lock_reply("room_lock.here", Some(&here));
        answered(&ui, &cmds, false, &[]);
        w.invoke_room_lock_action("on".into());
        type_pin(&ui, "2580");
        type_pin(&ui, "2580");
        assert!(ui.room_locked() && dir.join(FILE).exists());
        assert_eq!(w.get_room_lock_view(), "on");
        assert_eq!(w.get_room_lock_summary(), "Kids room");
        assert_eq!(w.get_page(), PAGE, "whoever turned it on is still there");
        // Checked again now that the mode is on: from here on the setup holds the voice to it.
        answered(&ui, &cmds, false, &[]);
        // Not in force by voice until the brain says so.
        assert_ne!(w.get_room_lock_trouble(), "");
        // The first answer is to what it was told at the start (off).
        let ok = json!({"ok": true});
        ui.room_lock_reply("room_lock.set", Some(&ok));
        assert_ne!(w.get_room_lock_trouble(), "");
        ui.room_lock_reply("room_lock.set", Some(&ok));
        assert_eq!(w.get_room_lock_trouble(), "");

        // Another PIN, then off, from the same page: each after the PIN in use, whoever is there.
        let shown = || (w.get_room_lock_view(), w.get_dialog());
        w.invoke_room_lock_action("change".into());
        assert_eq!(shown(), ("on".into(), "pin".into()));
        type_pin(&ui, "1470");
        assert_eq!(shown(), ("on".into(), "pin".into()));
        type_pin(&ui, "2580");
        assert_eq!(shown(), ("new".into(), "".into()));
        type_pin(&ui, "1470");
        type_pin(&ui, "1470");
        open(&ui, "home");
        // Off the page its buttons do nothing.
        w.invoke_room_lock_action("off".into());
        assert!(ui.room_locked());
        open(&ui, PAGE);
        type_pin(&ui, "2580");
        assert_eq!(w.get_page(), "home");
        type_pin(&ui, "1470");
        assert_eq!(w.get_page(), PAGE);
        w.invoke_room_lock_action("off".into());
        assert_eq!(shown(), ("on".into(), "pin".into()));
        type_pin(&ui, "2580");
        w.invoke_pin_key("cancel".into());
        assert_eq!(shown(), ("on".into(), "".into()));
        assert!(ui.room_locked());
        w.invoke_room_lock_action("off".into());
        type_pin(&ui, "1470");
        assert!(!ui.room_locked() && !dir.join(FILE).exists());
        assert_eq!(w.get_room_lock_view(), "off");
        open(&ui, "home");
        open(&ui, "settings");
        assert_eq!(w.get_page(), "settings");
        done(&dir);
    }

    /// Every picture of the page (`--state room-lock*`) is its own, and the others have its row.
    #[test]
    fn the_pictures_of_the_page_differ() {
        // Each on a thread of its own: a thread has one screen.
        let shown = |state: &'static str| {
            std::thread::spawn(move || {
                let (ui, dir) = headless_demo(state);
                let w = &ui.screen;
                assert_eq!(w.get_desk_page(), PAGE, "{state}");
                let v = (
                    w.get_room_lock_view().to_string(),
                    w.get_room_lock_name().to_string(),
                    w.get_room_lock_trouble().to_string(),
                    w.get_room_lock_can_turn_on(),
                    w.get_room_lock_can_retry(),
                    w.get_room_lock_can_repair(),
                );
                done(&dir);
                v
            })
            .join()
            .unwrap()
        };
        let off = shown("room-lock");
        assert_eq!((off.0.as_str(), off.3), ("off", true));
        assert_ne!(off.1, "");
        let no_room = shown("room-lock-no-room");
        assert!(no_room.4 && !no_room.3 && !no_room.2.is_empty());
        let repair = shown("room-lock-repair");
        assert!(repair.5 && !repair.3 && !repair.2.is_empty());
        assert_eq!(shown("room-lock-on").0, "on");
        assert_eq!(shown("room-lock-new").0, "again");
        let (ui, dir) = headless_demo("settings-end");
        assert_eq!(ui.screen.get_room_lock_summary(), "Off");
        done(&dir);
    }

    /// Digits left in a pad that closed by itself are not the next one's, which takes nothing
    /// for its first moment.
    #[test]
    fn a_pad_that_closed_leaves_no_digit() {
        let (ui, dir, _rx) = locked("lock-digits");
        let w = &ui.screen;
        ui.panel.borrow_mut().on = true;
        let ask = |peer: &str| {
            ui.panel_sessions.borrow_mut().skip_pause();
            ui.panel_call(&json!({"op": "pair.request", "peer": peer,
                "agent": {"browser": "Chrome", "os": "macOS"}}))
        };
        ask("192.0.2.24");
        type_pin(&ui, "258");
        assert_eq!(w.get_pin_dots(), 3);
        // Nobody finished: the request runs out.
        let now = Now::system();
        ui.panel_sessions.borrow_mut().expire(Now {
            mono: now.mono + crate::panel::sessions::REQUEST_TTL,
            ..now
        });
        ui.tick_panel();
        assert_eq!(w.get_dialog(), "");
        let r = ask("192.0.2.25");
        assert_eq!((w.get_dialog(), w.get_pin_dots()), ("panel-ask".into(), 0));
        w.invoke_pin_key("0".into());
        assert_eq!(w.get_pin_dots(), 0, "it just appeared");
        assert_eq!(
            ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["status"],
            "waiting"
        );
        done(&dir);
    }

    /// Nor in the page that chooses the PIN, left with some digits in.
    #[test]
    fn a_new_pin_left_halfway_leaves_no_digit() {
        let (ui, dir, _rx) = headless_ui_rx("lock-digits-new");
        ui.end_loading();
        let w = &ui.screen;
        let cmds = with_setup(&ui);
        let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
        for _ in 0..2 {
            open(&ui, PAGE);
            ui.room_lock_reply("room_lock.here", Some(&here));
            answered(&ui, &cmds, false, &[]);
            w.invoke_room_lock_action("on".into());
            assert_eq!(
                (w.get_room_lock_view(), w.get_pin_dots()),
                ("new".into(), 0)
            );
            type_pin(&ui, "258");
            open(&ui, "settings");
        }
        done(&dir);
    }

    /// Home Assistant's view itself, without a helper (its own page says so).
    pub(in crate::ui::screen) fn view_of(ui: &Screen, dir: &Path) -> Rc<Casa<CompanionWindow>> {
        Casa::new(
            ui.clone(),
            WebOptions {
                cfg: WebCfg {
                    governor: String::new(),
                    ..Default::default()
                },
                locales: locale::repo_locales(),
                language: "en".into(),
                state_dir: dir.into(),
                gpu: false,
                page: "http://ha.example/lovelace/0".into(),
            },
        )
    }

    /// A timer takes the view away and gives it back, whichever of the two clocks (the view's,
    /// the screen's) looks first; once the pages lock it closes, and does not come back.
    #[test]
    fn the_view_comes_back_after_a_timer_and_closes_when_locked() {
        let (ui, dir, _rx) = locked("lock-view-back");
        let w = &ui.screen;
        let casa = view_of(&ui, &dir);
        ui.view.set(Phase::Home);
        casa.open();
        assert!(!visible());
        assert_eq!(w.get_dialog(), "pin");
        type_pin(&ui, "2580");
        casa.open();
        assert!(visible());
        ui.view.set(Phase::Ringing);
        casa.housekeeping();
        assert!(!visible());
        let later = Instant::now() + VIEW_OPENS + Duration::from_secs(1);
        ui.tick_room_lock(later, false);
        ui.view.set(Phase::Home);
        ui.tick_room_lock(later, false);
        casa.housekeeping();
        assert!(visible(), "back after the timer, without the PIN again");
        assert_eq!(w.get_dialog(), "");

        // Nobody there for two minutes: it closes.
        ui.tick_room_lock(Instant::now() + UNLOCK_IDLE + Duration::from_secs(1), false);
        casa.housekeeping();
        assert!(!visible());
        casa.housekeeping();
        assert!(!visible() && !ui.view_allowed());

        // Locked while the timer rings: it does not come back, nor asks.
        casa.open();
        type_pin(&ui, "2580");
        casa.open();
        ui.view.set(Phase::Ringing);
        casa.housekeeping();
        ui.lock_away("the screen is off");
        ui.view.set(Phase::Home);
        casa.housekeeping();
        assert!(!visible());
        assert_eq!(w.get_dialog(), "");
        // Nor is a pass that nothing opened good for long.
        ui.pass_view();
        ui.tick_room_lock(later, false);
        assert!(!ui.view_allowed());
        done(&dir);
    }

    /// Home Assistant is being linked from a phone: nobody touches the screen meanwhile.
    #[test]
    fn the_link_by_phone_has_time() {
        let (ui, dir, _rx) = locked("lock-link");
        let w = &ui.screen;
        open(&ui, "settings");
        type_pin(&ui, "2580");
        open(&ui, "setup");
        let now = Instant::now();
        ui.tick_room_lock(now + UNLOCK_IDLE + Duration::from_secs(1), false);
        assert_eq!(w.get_page(), "setup");
        ui.tick_room_lock(now + PAGE_HOLD + Duration::from_secs(1), false);
        assert_eq!(w.get_page(), "home", "not for ever");
        assert!(!ui.page_allowed("settings"));
        done(&dir);
    }

    /// With the pad open under a question the remote screen sends and takes nothing.
    #[test]
    fn the_remote_screen_is_hidden_while_a_question_needs_the_pin() {
        let (ui, dir, _rx) = locked("lock-remote");
        // Someone is looking (their sign is up).
        ui.remote.borrow_mut().sign = "Chrome".into();
        assert_eq!(ui.remote_hidden_now(), None);
        let until = super::super::now_unix() as i64 + 60;
        ui.house
            .borrow_mut()
            .confirm(42, "Turn it off?".into(), vec![], until, true, ui.now());
        ui.render_house();
        assert!(ui.screen.get_ask_needs_pin());
        assert_eq!(ui.remote_hidden_now(), Some("confirm"));
        ui.house.borrow_mut().clear_question();
        ui.render_house();
        assert_eq!(ui.remote_hidden_now(), None);
        open(&ui, "settings");
        assert_eq!(ui.screen.get_dialog(), "pin");
        assert_eq!(ui.remote_hidden_now(), Some("confirm"));
        done(&dir);
    }

    /// A question about the whole house names a few of its devices: the pad fits the screen.
    #[test]
    fn a_question_about_many_devices_fits() {
        let (ui, dir, _rx) = locked("lock-many");
        let names: Vec<String> = (1..=40).map(|n| format!("Light number {n}")).collect();
        let until = super::super::now_unix() as i64 + 60;
        ui.house
            .borrow_mut()
            .confirm(42, "Turn them off?".into(), names, until, true, ui.now());
        ui.render_house();
        assert_eq!(
            ui.screen.get_ask_names(),
            "Light number 1, Light number 2 and 38 more"
        );
        done(&dir);
    }

    /// The setup's check: no turning on before it has answered, with something missing, or when
    /// nobody can tell; what is missing is said, with "Repair", which makes it so.
    #[test]
    fn it_turns_on_only_with_the_voice_sealed() {
        let (ui, dir, _rx) = headless_ui_rx("lock-seal");
        ui.end_loading();
        let w = &ui.screen;
        let l = locale::load(&locale::repo_locales(), "en").unwrap();
        let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
        let refused = || {
            assert!(!w.get_room_lock_can_turn_on());
            w.invoke_room_lock_action("on".into());
            assert_eq!(w.get_room_lock_view(), "off");
        };
        // No setup here (Home Assistant's address is not known): nobody can tell.
        open(&ui, PAGE);
        ui.room_lock_reply("room_lock.here", Some(&here));
        refused();
        assert_eq!(w.get_room_lock_trouble(), l.text(Gap::Unchecked.key()));
        open(&ui, "settings");

        let cmds = with_setup(&ui);
        open(&ui, PAGE);
        ui.room_lock_reply("room_lock.here", Some(&here));
        // Asked, not answered yet: no "Repair" either.
        refused();
        assert_ne!(w.get_room_lock_trouble(), "");
        assert!(!w.get_room_lock_trouble_bad() && !w.get_room_lock_can_repair());
        // Home Assistant's own tools next to the brain's: said in words, the first thing first.
        answered(&ui, &cmds, false, &[Gap::OtherTools, Gap::Satellite]);
        refused();
        assert_eq!(
            w.get_room_lock_trouble(),
            l.text("seal_other_tools").replace("{name}", "Alfred")
        );
        assert!(w.get_room_lock_trouble_bad() && w.get_room_lock_can_repair());
        // "Repair" is the one that leaves the brain's tools alone, not the setup's usual one. It
        // may not be enough (no AI in Home Assistant): no turning on.
        w.invoke_room_lock_action("repair".into());
        assert!(!w.get_room_lock_can_repair(), "one at a time");
        answered(&ui, &cmds, true, &[Gap::NoAi]);
        refused();
        w.invoke_room_lock_action("repair".into());
        answered(&ui, &cmds, true, &[]);
        assert_eq!(w.get_room_lock_trouble(), "");
        assert!(w.get_room_lock_can_turn_on());
        // The setup's thread gone without a word: not sealed.
        drop(cmds);
        w.invoke_room_lock_action("check".into());
        ui.room_lock_reply("room_lock.here", Some(&here));
        ui.tick_room_lock(Instant::now(), false);
        refused();
        assert!(w.get_room_lock_can_repair());
        done(&dir);
    }

    /// On already and something changed in Home Assistant: the page says what keeps the voice
    /// off, and its "Repair" asks for the same repair.
    #[test]
    fn on_and_no_longer_sealed_the_page_says_why() {
        let (ui, dir, _rx) = locked("lock-unsealed");
        let w = &ui.screen;
        let cmds = with_setup(&ui);
        open(&ui, PAGE);
        assert_eq!(cmds.try_iter().count(), 0, "nothing before the PIN");
        type_pin(&ui, "2580");
        assert_eq!(w.get_room_lock_view(), "on");
        answered(&ui, &cmds, false, &[Gap::LocalCommands]);
        let l = locale::load(&locale::repo_locales(), "en").unwrap();
        let why = l.text("seal_local_commands").replace("{name}", "Alfred");
        assert_eq!(w.get_room_lock_trouble(), why);
        assert!(w.get_room_lock_trouble_bad() && w.get_room_lock_can_repair());
        w.invoke_room_lock_action("repair".into());
        answered(&ui, &cmds, true, &[]);
        assert_ne!(w.get_room_lock_trouble(), why);
        assert!(!w.get_room_lock_can_repair());
        done(&dir);
    }

    /// The screen and the brain itself on their socket: turned on from the page, a command on
    /// another room asks for the PIN on the pad and goes with it, turned off everything goes.
    #[test]
    fn with_the_brain_from_the_page_to_the_pin() {
        let rooms = house::Fake {
            exposed: house::exposed(&[
                ("light.living", "Living room light", ""),
                ("cover.living", "Living room blind", "shutter"),
            ]),
            areas: vec![
                ("light.living", "Living room"),
                ("cover.living", "Living room"),
                ("assist_satellite.kids", "Kids room"),
            ],
            states: vec![("assist_satellite.kids", "Alfred Kids")],
            ..house::Fake::default()
        };
        let (mut cfg, brain_dir) = house::setup("screen", &house::fake_ha(rooms.clone()));
        cfg.jobs.satellite_entity = "assist_satellite.kids".into();
        let b = std::sync::Arc::new(brain::agent::Brain::new(cfg).unwrap());
        // The socket is there before the screen looks for it.
        let (ui, dir, rx) = headless_ui_with("lock-brain", true, |dir| {
            let hub = std::sync::Arc::new(brain::control::Hub::default());
            b.set_hub(hub.clone());
            let sock = dir.join("brain.sock").display().to_string();
            brain::control::start(b.clone(), hub, &sock).unwrap();
        });
        ui.end_loading();
        let w = &ui.screen;
        let until = |what: &str, done: &dyn Fn() -> bool| {
            for _ in 0..1000 {
                b.poll_questions();
                ui.poll_brain();
                ui.tick_room_lock(Instant::now(), false);
                if done() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("never: {what}");
        };
        let moved = || {
            let mut all = house::services(&rooms);
            all.retain(|s| !s.starts_with("scene.create"));
            all
        };

        let cmds = with_setup(&ui);
        open(&ui, PAGE);
        answered(&ui, &cmds, false, &[]);
        until("its room", &|| w.get_room_lock_name() == "Kids room");
        assert!(w.get_room_lock_can_turn_on());
        w.invoke_room_lock_action("on".into());
        type_pin(&ui, "2580");
        type_pin(&ui, "2580");
        assert_eq!(w.get_room_lock_view(), "on");
        until("the brain held to it", &|| {
            b.room_lock().as_deref() == Some("kids_room")
        });
        // The voice goes out from here on.
        until("the body told so", &|| ui.presence.borrow().held());

        sent(&rx);
        let close = json!({"entity_id": "cover.living", "service": "close_cover"});
        b.mcp_call("home_control", &close);
        let mut asked = Vec::new();
        for _ in 0..1000 {
            ui.poll_brain();
            asked.extend(sent(&rx).into_iter().filter_map(|e| match e {
                UiEvent::PinQuestion(id, _) => Some(id),
                UiEvent::Question(..) => panic!("without the PIN"),
                _ => None,
            }));
            if !asked.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let [id] = asked[..] else {
            panic!("one question: {asked:?}")
        };
        let answers = || {
            let mut v = sent(&rx);
            v.retain(|e| matches!(e, UiEvent::PinAnswer(_) | UiEvent::QuestionAnswer { .. }));
            v
        };
        type_pin(&ui, "0000");
        assert_eq!(answers(), []);
        type_pin(&ui, "2580");
        assert_eq!(answers(), [UiEvent::PinAnswer(id)]);
        assert_eq!(moved(), Vec::<String>::new());
        // As the core sends it on.
        let yes = brain_link::confirm_answer(id, true, Via::Pin);
        ui.brain.as_ref().unwrap().send(yes);
        until("the blind", &|| !moved().is_empty());
        assert_eq!(moved(), ["cover.close_cover cover.living"]);
        until("the question over", &|| ui.asking.get().is_none());

        open(&ui, PAGE);
        if w.get_dialog() == "pin" {
            type_pin(&ui, "2580");
        }
        w.invoke_room_lock_action("off".into());
        type_pin(&ui, "2580");
        until("the brain free", &|| b.room_lock().is_none());
        b.mcp_call(
            "home_control",
            &json!({"entity_id": "light.living", "service": "turn_off"}),
        );
        assert_eq!(moved().last().unwrap(), "light.turn_off light.living");
        done(&dir);
        done(&brain_dir);
    }

    /// The brain hears of the room at every connection and at every change, once, and again (at
    /// the next minute) until it takes it.
    #[test]
    fn the_brain_is_told_until_it_takes_it() {
        let kids = || Some(Some("kids_room".to_string()));
        let ok = json!({"ok": true});
        let old = json!({"ok": false, "error": "unknown command room_lock.set"});
        let mut t = Told::default();
        // Not there: nothing is asked of it, minute after minute.
        assert_eq!(t.next(Some(None)), None);
        t.connected(false);
        assert_eq!(t.next(kids()), None);

        t.connected(true);
        assert_eq!(t.next(kids()), kids());
        assert_eq!(t.next(kids()), None, "on its way");
        assert_eq!(t.known, None);
        assert!(!t.answered(Some(&ok)));
        assert_eq!(t.known, kids());
        assert_eq!(t.next(kids()), None, "taken");

        // Turned off: one answer that does not come, said once, then asked again.
        assert_eq!(t.next(Some(None)), Some(None));
        assert!(t.answered(None));
        assert_eq!(t.known, None);
        assert_eq!(t.next(Some(None)), Some(None));
        assert!(!t.answered(None), "said already");
        assert_eq!(t.next(Some(None)), Some(None));
        assert!(!t.answered(Some(&old)), "an old brain holds nothing");
        assert_eq!(t.known, Some(None));
        // Which is not enough to hold it to a room.
        assert_eq!(t.next(kids()), kids());
        assert!(t.answered(Some(&old)));
        assert_eq!(t.known, None);

        // Another connection: told again, also with an answer of the one before still to come.
        assert_eq!(t.next(kids()), kids());
        t.connected(false);
        assert_eq!(t.next(kids()), None);
        t.connected(true);
        assert_eq!(t.next(kids()), kids());
        assert!(t.answered(None));
        assert_eq!(t.next(kids()), None, "the second is on its way");
        assert!(!t.answered(Some(&ok)));
        assert_eq!(t.known, kids());
        t.connected(true);
        assert_eq!(t.next(kids()), kids());
        assert!(!t.answered(Some(&ok)));

        // Two changes in a row: the answers are theirs, in order.
        assert_eq!(t.next(Some(None)), Some(None));
        assert_eq!(t.next(kids()), kids());
        t.answered(Some(&ok));
        assert_eq!(t.known, Some(None));
        t.answered(Some(&ok));
        assert_eq!(t.known, kids());
        // A file nobody can read: it keeps the room it knows.
        assert_eq!(t.next(None), None);

        // Turned off, and the brain cannot save it: it still holds the room, and is told again.
        let full = json!({"ok": false, "error": "the room lock was not saved: disk full"});
        assert_eq!(t.next(Some(None)), Some(None));
        assert!(t.answered(Some(&full)));
        assert_eq!(t.known, None);
        assert_eq!(t.next(Some(None)), Some(None));
        assert!(!t.answered(Some(&ok)));
        assert_eq!(t.known, Some(None));
    }

    /// The core sends no speech until the brain has said, on this connection, that it holds the
    /// device to its room ([`crate::ha::presence::Presence::held`]).
    #[test]
    fn the_voice_waits_for_a_brain_that_holds_the_room() {
        let (ui, dir, _rx) = locked("lock-held");
        let held = || ui.presence.borrow().held();
        let set = |answer: Option<&Value>| ui.room_lock_reply("room_lock.set", answer);
        let ok = json!({"ok": true});
        let old = json!({"ok": false, "error": "unknown command \"room_lock.set\""});
        let minute = || ui.tick_room_lock(Instant::now(), true);
        assert!(!held());
        ui.room_lock_brain(true);
        assert!(!held(), "told, not answered");
        for refused in [None, Some(&old)] {
            set(refused);
            assert!(!held(), "{refused:?}");
            minute();
        }
        set(Some(&ok));
        assert!(held());
        // The brain gone, or another one there: not known until it answers.
        ui.room_lock_brain(false);
        assert!(!held());
        ui.room_lock_brain(true);
        assert!(!held());
        set(Some(&ok));
        assert!(held());
        // Another room of the same connection: neither until it is taken.
        ui.room_lock
            .borrow_mut()
            .lock
            .enable("attic", "Attic", "2580", &mut system_random)
            .unwrap();
        minute();
        assert!(!held());
        set(Some(&ok));
        assert!(held());
        // A file nobody can read says no room: the brain may hold one or none.
        std::fs::write(dir.join(FILE), "?").unwrap();
        minute();
        assert!(ui.room_locked() && !held());
        ui.room_lock_brain(true);
        assert!(!held());
        // Off: nothing to hold it to.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        minute();
        set(Some(&ok));
        assert!(!ui.room_locked() && !held());
        done(&dir);
    }

    /// The mode turned off and the brain still held to the room (it cannot save it): the page
    /// says so, and the brain is told again every minute.
    #[test]
    fn off_and_the_brain_not_yet_the_page_says_so() {
        let (ui, dir, _rx) = locked("lock-off-not-told");
        let w = &ui.screen;
        let cmds = with_setup(&ui);
        let ok = json!({"ok": true});
        let full = json!({"ok": false, "error": "the room lock was not saved: disk full"});
        let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
        ui.room_lock_brain(true);
        ui.room_lock_reply("room_lock.set", Some(&ok));
        open(&ui, PAGE);
        type_pin(&ui, "2580");
        answered(&ui, &cmds, false, &[]);
        assert_eq!(w.get_room_lock_trouble(), "");
        w.invoke_room_lock_action("off".into());
        type_pin(&ui, "2580");
        ui.room_lock_reply("room_lock.here", Some(&here));
        assert_eq!(w.get_room_lock_view(), "off");
        assert_eq!(w.get_room_lock_trouble(), "", "on its way");
        ui.room_lock_reply("room_lock.set", Some(&full));
        assert_ne!(w.get_room_lock_trouble(), "");
        ui.tick_room_lock(Instant::now(), true);
        ui.room_lock_reply("room_lock.set", Some(&ok));
        assert_eq!(w.get_room_lock_trouble(), "");
        done(&dir);
    }

    /// The same from the screen: the connection, the minutes, a change of the mode.
    #[test]
    fn the_brain_is_told_from_the_screen() {
        let (ui, dir, _rx) = locked("lock-tell");
        let sent = || ui.room_lock.borrow().told.sent.clone();
        let ok = json!({"ok": true});
        ui.tick_room_lock(Instant::now(), true);
        assert!(sent().is_empty(), "no brain, no request");
        ui.room_lock_brain(true);
        assert_eq!(sent(), [Some("kids_room".to_string())]);
        ui.room_lock_reply("room_lock.set", None);
        ui.tick_room_lock(Instant::now(), false);
        assert!(sent().is_empty(), "not every second");
        ui.tick_room_lock(Instant::now(), true);
        assert_eq!(sent().len(), 1);
        ui.room_lock_reply("room_lock.set", Some(&ok));
        ui.tick_room_lock(Instant::now(), true);
        assert!(sent().is_empty(), "taken");
        // The file removed from a terminal: off for the brain too.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        ui.tick_room_lock(Instant::now(), true);
        assert_eq!(sent(), [None]);
        done(&dir);
    }

    /// Never of a file nobody can read.
    #[test]
    fn what_the_brain_is_told() {
        let mut l = LockUi::new(None);
        assert_eq!(l.wanted_room(), Some(None));
        l.lock
            .enable("kids_room", "Kids room", "2580", &mut system_random)
            .unwrap();
        assert_eq!(l.wanted_room(), Some(Some("kids_room".into())));
        let dir = std::env::temp_dir().join(format!("hc-lock-told-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "?").unwrap();
        assert_eq!(LockUi::new(Some(&dir)).wanted_room(), None);
        done(&dir);
    }

    /// A finger on the screen, 1280 x 800, at (x, y). Over Home Assistant's view it is the page's
    /// unless [`Ui::house_overlay`] says otherwise, as on the device.
    pub(in crate::ui::screen) fn tap(ui: &Screen, x: f32, y: f32) {
        use slint::ComponentHandle;
        use slint::platform::{PointerEventButton, WindowEvent};
        let w = ui.screen.window();
        let size = slint::LogicalSize::new(1280.0, 800.0);
        w.dispatch_event(WindowEvent::Resized { size });
        if visible() && !ui.house_overlay(x, y) {
            return;
        }
        let button = PointerEventButton::Left;
        let position = slint::LogicalPosition::new(x, y);
        w.dispatch_event(WindowEvent::PointerPressed { position, button });
        w.dispatch_event(WindowEvent::PointerReleased { position, button });
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
        }
    }

    /// Touches down the column at `x`, from `y`, until the dialog on screen changes: a button
    /// found where it is drawn. False: no touch reached one.
    pub(in crate::ui::screen) fn tap_down(ui: &Screen, x: f32, mut y: f32) -> bool {
        let before = ui.screen.get_dialog();
        while y < 790.0 && ui.screen.get_dialog() == before {
            tap(ui, x, y);
            y += 20.0;
        }
        ui.screen.get_dialog() != before
    }

    /// 2, 5, 8, 0 with a finger: the middle column of the pad drawn around `cx`, its keys found
    /// by the dots. How many took their touch.
    pub(in crate::ui::screen) fn pin_by_touch(ui: &Screen, cx: f32) -> usize {
        let w = &ui.screen;
        let dialog = w.get_dialog();
        let (mut found, mut y) = (0, 200.0);
        while y < 780.0 && found < 4 {
            let before = w.get_pin_dots();
            tap(ui, cx, y);
            if w.get_pin_dots() != before || w.get_dialog() != dialog {
                found += 1;
                // Past this key (84 high): one touch each.
                y += 90.0;
            } else {
                y += 10.0;
            }
        }
        found
    }

    /// The board opened, and slid to its place (400 ms).
    pub(in crate::ui::screen) fn open_board(ui: &Screen) {
        open(ui, "board");
        slint::platform::update_timers_and_animations();
        std::thread::sleep(Duration::from_millis(450));
        slint::platform::update_timers_and_animations();
    }

    /// A finger on the keys, as drawn: on the pad over the settings.
    #[test]
    fn the_pad_by_touch() {
        let (ui, dir, _rx) = locked("lock-touch");
        let w = &ui.screen;
        // A tile of More as a finger opens it: the layout's own page change, with its handlers.
        open(&ui, "altro");
        tap(&ui, 1036.0, 556.0);
        assert_eq!(
            (w.get_page(), w.get_desk_page(), w.get_dialog()),
            ("altro".into(), "altro".into(), "pin".into())
        );
        assert_eq!(pin_by_touch(&ui, 828.0), 4);
        assert_eq!(w.get_page(), "settings");
        done(&dir);
    }

    /// The empty board's "Open Access from the browser": the pad is over the board, not under it.
    #[test]
    fn the_pad_by_touch_from_the_empty_board() {
        let (ui, dir, _rx) = locked("lock-touch-board");
        let w = &ui.screen;
        open_board(&ui);
        assert_eq!(w.get_dialog(), "board-intro");
        assert!(tap_down(&ui, 860.0, 400.0));
        assert_eq!(
            (w.get_page(), w.get_dialog()),
            ("board".into(), "pin".into())
        );
        assert_eq!(pin_by_touch(&ui, 640.0), 4);
        assert_eq!((w.get_page(), w.get_dialog()), ("panel".into(), "".into()));
        done(&dir);
    }

    /// A view asked by voice while the board is on screen.
    #[test]
    fn the_pad_by_touch_for_a_view_over_the_board() {
        let (ui, dir, _rx) = locked("lock-touch-view");
        ui.show_demo_board(1);
        open_board(&ui);
        ui.view_by_voice(View::Path("/lovelace/0".into()));
        ui.view.set(Phase::Home);
        ui.tick_room_lock(Instant::now(), false);
        assert_eq!(ui.screen.get_dialog(), "pin");
        assert_eq!(pin_by_touch(&ui, 640.0), 4);
        assert_eq!(ui.screen.get_dialog(), "");
        assert!(ui.view_allowed());
        done(&dir);
    }

    /// Someone rings from another room while the pad is open: their window is over it.
    #[test]
    fn a_call_is_answered_over_the_pad() {
        use crate::intercom::{Shown, View};
        let (ui, dir, rx) = locked("lock-touch-call");
        open(&ui, "settings");
        assert_eq!(ui.screen.get_dialog(), "pin");
        ui.show_intercom(Some(&View {
            shown: Shown::Incoming,
            name: "Kitchen".into(),
        }));
        sent(&rx);
        for y in (400..700).step_by(20) {
            tap(&ui, 980.0, y as f32);
        }
        let calls = sent(&rx);
        assert!(
            calls.iter().any(|e| matches!(e, UiEvent::Intercom(_))),
            "{calls:?}"
        );
        done(&dir);
    }
}
