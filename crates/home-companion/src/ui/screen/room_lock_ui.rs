// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of "Only its own room" ([`crate::room_lock`]): the pages and Home Assistant's
//! view behind the PIN, the pad wherever it opens, Settings → Advanced → Only its own room, and what the brain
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
    ("recipe", true),
    ("notes", true),
    ("to-check", true),
    ("intercom", true),
    ("weather", true),
    ("city", true),
    ("trends", true),
    ("music", true),
    ("radio", true),
    ("stations", true),
    ("news", true),
    ("sounds", true),
    ("what", true),
    ("camera", true),
    ("photo", true),
    ("photos", true),
    // What the card on the home shows already; one asked by voice waits for the PIN (`view_by_voice`).
    ("house-camera", true),
    // Someone's phone, shown by that phone: nothing of the device's. What is under it goes home
    // when it starts, so its end opens nothing.
    ("mirror", true),
    // An install under way after its restart, to look at: no button on it, and it goes home by
    // itself when there is none (update_ui.rs, `watch_update`). The Updates page asks for the PIN.
    ("updating", true),
    ("settings", false),
    ("voice", false),
    ("language", false),
    ("volume", false),
    ("screen", false),
    ("home-look", false),
    ("advanced", false),
    ("widgets", false),
    ("poses", false),
    ("usage", false),
    ("ha-lists", false),
    // The family's week; the home's card says the next one only.
    ("agenda", false),
    ("memories", false),
    ("chat", false),
    ("panel", false),
    ("player", false),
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
    // What the home's card says, whole.
    ("briefing", true),
    ("photo-delete", true),
    ("update-result", true),
    ("board-intro", true),
    // What the board's tiles, free too, do already.
    ("tile", true),
    // Someone is at the door, not in the settings: they answer for themselves.
    ("panel-ask", true),
    ("remote-ask", true),
    ("player-ask", true),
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
    /// Settings → Advanced → Only its own room: "Turn off".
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
    /// A new server asks to play here.
    Player,
    /// Something behind the PIN was touched ([`Wanted`]).
    Door,
    /// Settings → Advanced → Only its own room: a new PIN.
    New,
}

/// Settings → Advanced → Only its own room: where the new PIN stands.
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
        // The cards' buttons come and go with it.
        self.refresh_home();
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

    /// The same for a server's question (player_ui.rs).
    pub(super) fn drop_player_pad(&self) {
        self.drop_pad(Pad::Player);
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
                self.open_view(v);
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

    /// The view, or the camera's own page where there is no view (the Echo Show).
    fn open_view(&self, v: View) {
        match v {
            View::Camera(c) if !crate::ui::webview::present() => self.house_camera_by_voice(c),
            v => crate::ui::webview::request_view(v),
        }
    }

    /// A view the brain asks for: open already, or its pad once the conversation is over.
    pub(super) fn view_by_voice(&self, v: View) {
        if self.view_allowed() {
            self.pass_view();
            self.open_view(v);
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
            super::player_ui::ASK if self.room_locked() => return Some(Pad::Player),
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
            if matches!(pad, Pad::Ask(_) | Pad::Browser | Pad::Player)
                && r.pad_since.elapsed() < ASK_READY_AFTER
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
                    Pad::Player => self.player_let_in(),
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
            Pad::Player => self.player_answered(false),
            Pad::Door => self.close_door(),
            Pad::New => {
                self.room_lock.borrow_mut().step = Step::Idle;
                self.refresh_room_lock();
            }
        }
        self.render_pin();
    }

    // ---- Settings → Advanced → Only its own room ----------------------------------------------------------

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
pub(super) mod tests;
