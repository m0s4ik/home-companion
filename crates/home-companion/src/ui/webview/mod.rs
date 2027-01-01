// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Casa": Home Assistant's own frontend inside the body.
//!
//! The web helper (`home-companion-web`, its own process) renders the page off screen and sends each
//! frame as a dma-buf over a Unix socket (web/PROTOCOL.md). Here, on the UI thread:
//!
//! - the frames become GL textures of Slint's own context (gl.rs) and are drawn by
//!   crates/home-companion/ui/pages/casa.slint over the companion screen; `presented` and `release` go
//!   back as the test viewer (crates/webview-viewer) does them, `presented` once the frame
//!   that used the texture has been rendered;
//! - touches on the page go to the helper (view pixels = the screen's logical pixels), except
//!   those on the home button and on the cards drawn here, and the swipe up from the bottom
//!   edge (gesture.rs), which goes home;
//! - `show` / `hide`, the CPU governor while visible, the helper's cgroup freezer after a
//!   while hidden (system.rs), the option menus, the warning before heavy views, the spinner
//!   and error card from `state`;
//! - the helper is never waited for: the socket is read on its own thread (link.rs) and
//!   written without blocking; a helper that stops reading is dropped after 3 s and the
//!   connection retried.
//!
//! The page is loaded at the helper's start, hidden, so "Casa" opens at once.

mod config;
pub mod controls;
mod fingers;
mod frames;
pub mod gesture;
pub mod gl;
mod helper;
mod labels;
pub mod link;
mod page;
mod requests;
pub mod sync;
pub mod system;
use config::OFFSCREEN_JS;
pub use config::{
    IDLE_PATH, WARM_MAX, WebCfg, hass_tokens, javascript_url, linked_hass_tokens, login_line,
    navigate_url, origin, page_url, url_line, view_path,
};
pub use labels::{CasaScreen, Labels, MenuRow};
use requests::{
    COMING_BACK, HA_DOWN, HA_LAST_SEEN, HOME_REQUESTED, LOGIN_REQUESTED, OPEN_REQUESTED, PRESENT,
    TAKEOVER, VISIBLE, take_view_request,
};
pub use requests::{
    coming_back, present, request_home, request_login, request_open, request_view, set_ha_link,
    visible,
};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, ModelRc, Timer, TimerMode, VecModel};
use webview_proto::{self as proto, LoadState, Message, TouchKind as WebTouch};

use super::Screen;
use super::backlight::WakeSource;
use super::screen::Ui;
use super::touch::{TouchEvent, TouchKind};
use crate::core::Phase;

#[cfg(test)]
thread_local! {
    static FLAGS: RefCell<std::collections::HashSet<&'static str>> = RefCell::default();
}

/// What the UI needs to run "Casa".
#[derive(Debug, Clone)]
pub struct WebOptions {
    pub cfg: WebCfg,
    pub locales: PathBuf,
    pub language: String,
    /// Where the language picked on screen is saved (settings.toml).
    pub state_dir: PathBuf,
    /// The GPU renderer draws the screen (set by the renderer; the page needs it).
    pub gpu: bool,
    /// The dashboard's full address (loaded at the first opening when `cfg.preload` is false).
    pub page: String,
}

#[derive(Debug, Clone, Copy)]
struct Shown {
    buffer: u32,
    seq: u64,
    received: Instant,
    /// Its `presented` was already sent (skipped while hidden, or a redraw of a shown frame).
    answered: bool,
    /// The helper dropped its buffer after it was set on screen.
    dropped: bool,
}

/// Who gets the current touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    None,
    Slint,
    Page,
    /// The home button (a tap goes home, a drag moves it).
    Button,
}

struct Conn {
    sock: Arc<OwnedFd>,
    generation: u64,
    out: VecDeque<Message>,
    stuck_since: Option<Instant>,
    freezer: system::Freezer,
    /// The helper can stop its web process alone (`pause`, protocol version 2): used instead of
    /// the freezer, so the page's WebSocket to Home Assistant stays open while it is hidden.
    pausable: bool,
    paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Ok,
    Loading,
    Error,
    Offline,
}

struct Inner {
    /// The helper has the dashboard (false: it waits on IDLE_PATH until the view opens).
    page_loaded: bool,
    /// The preload: the helper draws the page, unseen, since then (until it is ready).
    warming: Option<Instant>,
    /// Created at the first frame (Slint's GL context exists by then).
    importer: Option<gl::Importer>,
    gpu: bool,
    labels: Labels,
    language: String,
    visible: bool,
    conn: Option<Conn>,
    status: Status,
    progress: f32,
    message: String,
    textures: HashMap<u32, gl::Imported>,
    /// Textures dropped while Slint may still draw them (buffer id, texture): freed once the
    /// Slint image is another one (or "Casa" is hidden) and a render has happened.
    doomed: Vec<(u32, gl::Imported)>,
    /// The buffer whose texture is the Slint image now.
    image_buffer: Option<u32>,
    pending: Option<Shown>,
    in_flight: Option<Shown>,
    on_screen: Option<u32>,
    last_shown: Option<Shown>,
    tick_queued: bool,
    menu: Option<u32>,
    confirm: Option<u32>,
    swipe: gesture::EdgeSwipe,
    /// The pull down from the top edge that brings the control center (unless the home button
    /// rests on the top edge: then that edge is its swipe's), and whether this touch is its.
    top: gesture::EdgeSwipe,
    top_touch: bool,
    /// When the home button and the indicator bar are shown, and whether they are now.
    controls: controls::Controls,
    controls_shown: bool,
    /// The sign on the home button that the page catches up or Home Assistant is lost, what is
    /// on screen of it (sign, time) and the turn of its arc.
    sync: sync::SyncSign,
    sync_shown: (sync::Sign, String),
    sync_turn: f32,
    /// Offline since then (the arrows turn only at times: [`sync::offline_turning`]).
    offline_since: Option<Instant>,
    /// Where the home button rests, and the touch on it.
    place: controls::Place,
    drag: Option<controls::Drag>,
    target: Target,
    governor: system::Governor,
    hidden_since: Instant,
    /// Counts the ways in and out: a late step of an older one does nothing.
    slide_gen: u32,
    last_touch: Instant,
    /// Show → first frame on screen (log).
    show_at: Option<Instant>,
    tap_at: Option<Instant>,
    freeze_note: bool,
    /// "Casa" asked to open ([`request_open`]): opens once a helper is connected (after a link
    /// it is starting again), or after 12 s whatever it is doing.
    open_wanted: Option<Instant>,
    /// When a frame was last given to Slint (the import is capped during a conversation).
    frame_set_at: Instant,
    /// The heavy view being asked about, and the ones opened before (no question again).
    confirm_path: Option<String>,
    heavy_opened: std::collections::HashSet<String>,
    /// The note under the toolbar goes away then.
    note_until: Option<Instant>,
    /// A view asked by the brain (request_view), applied when the view opens.
    view_wanted: Option<String>,
    /// The page is not the dashboard (a view asked by the brain): back to it when hidden.
    navigated: bool,
}

/// During "Okay Alfred" over the view, frames are imported at most this often (the CPU is for
/// the speech; the dashboard only needs to show the switch flip).
pub const CONVERSATION_FRAME: Duration = Duration::from_millis(100);
/// The conversation bar's area (logical pixels): touches there are Slint's.
pub const BAR: (f32, f32, f32, f32) = (280.0, 0.0, 1000.0, 160.0);

pub struct Casa<S: Screen> {
    ui: Rc<Ui<S>>,
    cfg: WebCfg,
    /// The dashboard's address (WebOptions::page).
    page: String,
    locales: PathBuf,
    state_dir: PathBuf,
    inner: RefCell<Inner>,
    queue: link::Queue,
    _link: Option<link::Link>,
    timer: Timer,
    this: RefCell<Weak<Self>>,
    stats: Cell<(u64, u64)>,
}

thread_local! {
    static DRAIN: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
}

impl<S: Screen> Casa<S> {
    /// Sets up "Casa" on the UI thread (after the window exists) and starts the connection.
    pub fn new(ui: Rc<Ui<S>>, opts: WebOptions) -> Rc<Self> {
        PRESENT.store(cfg!(feature = "gpu"), Ordering::Relaxed);
        if !opts.gpu {
            log::warn!("web view: not the GPU renderer: \"Casa\" shows a card instead of the page");
        }
        let text = locale::load_or_english(&opts.locales, &opts.language).ok();
        let name = ui.character_name();
        let labels = text
            .as_ref()
            .map(|t| Labels::of(t, &name))
            .unwrap_or_default();
        let now = Instant::now();
        let queue: link::Queue = Default::default();
        let drain_queued = Arc::new(AtomicBool::new(false));
        let link = if opts.gpu {
            let q = queue.clone();
            let flag = drain_queued.clone();
            let hello = proto::Hello {
                version: proto::VERSION,
                width: 1280,
                height: 800,
                scale_milli: (opts.cfg.scale * 1000.0).round() as u32,
            };
            match link::spawn(opts.cfg.socket.clone().into(), hello, q, move || {
                if !flag.swap(true, Ordering::AcqRel) {
                    let flag = flag.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        flag.store(false, Ordering::Release);
                        DRAIN.with(|d| {
                            if let Some(f) = &*d.borrow() {
                                f();
                            }
                        });
                    });
                }
            }) {
                Ok(l) => Some(l),
                Err(e) => {
                    log::error!("web view: link thread: {e}");
                    None
                }
            }
        } else {
            None
        };
        let casa = Rc::new(Casa {
            ui,
            inner: RefCell::new(Inner {
                importer: None,
                gpu: opts.gpu,
                labels,
                language: opts.language.clone(),
                visible: false,
                conn: None,
                page_loaded: false,
                warming: None,
                status: Status::Offline,
                progress: 0.0,
                message: String::new(),
                textures: HashMap::new(),
                doomed: Vec::new(),
                image_buffer: None,
                pending: None,
                in_flight: None,
                on_screen: None,
                last_shown: None,
                tick_queued: false,
                menu: None,
                confirm: None,
                swipe: if opts.cfg.edge_swipe {
                    gesture::EdgeSwipe::default()
                } else {
                    gesture::EdgeSwipe::new(800.0, -1.0, 120.0, 16.0)
                },
                top: {
                    let mut g = gesture::EdgeSwipe::new(800.0, 20.0, 64.0, 16.0);
                    g.set_side(controls::Edge::Top);
                    g
                },
                top_touch: false,
                controls: controls::Controls::new(opts.cfg.home_button_seconds),
                controls_shown: false,
                sync: sync::SyncSign::default(),
                sync_shown: (sync::Sign::None, String::new()),
                sync_turn: 0.0,
                offline_since: None,
                place: saved_place(&opts.state_dir),
                drag: None,
                target: Target::None,
                governor: system::Governor::new(&opts.cfg.governor),
                hidden_since: now,
                slide_gen: 0,
                last_touch: now,
                show_at: None,
                tap_at: None,
                freeze_note: false,
                open_wanted: None,
                frame_set_at: now,
                confirm_path: None,
                heavy_opened: Default::default(),
                note_until: None,
                view_wanted: None,
                navigated: false,
            }),
            cfg: opts.cfg,
            page: opts.page,
            locales: opts.locales,
            state_dir: opts.state_dir,
            queue,
            _link: link,
            timer: Timer::default(),
            this: RefCell::new(Weak::new()),
            stats: Cell::new((0, 0)),
        });
        *casa.this.borrow_mut() = Rc::downgrade(&casa);
        casa.wire();
        casa
    }

    fn weak(&self) -> Weak<Self> {
        self.this.borrow().clone()
    }

    fn wire(self: &Rc<Self>) {
        let s = &self.ui.screen;
        s.casa_set_edge_swipe(self.cfg.edge_swipe);
        s.casa_set_face(self.ui.face());
        self.show_button(None);
        self.apply_labels();
        self.show_status();
        let w = Rc::downgrade(self);
        s.casa_on_home(move || {
            if let Some(c) = w.upgrade() {
                c.close("home button");
            }
        });
        let w = Rc::downgrade(self);
        s.casa_on_retry(move || {
            if let Some(c) = w.upgrade() {
                c.send(Message::Reload);
            }
        });
        let w = Rc::downgrade(self);
        s.casa_on_menu_chosen(move |i| {
            if let Some(c) = w.upgrade() {
                c.menu_answer(i);
            }
        });
        let w = Rc::downgrade(self);
        s.casa_on_confirm(move |yes| {
            if let Some(c) = w.upgrade() {
                c.confirm_answer(yes);
            }
        });
        let w = Rc::downgrade(self);
        DRAIN.with(|d| {
            *d.borrow_mut() = Some(Box::new(move || {
                if let Some(c) = w.upgrade() {
                    c.drain();
                }
            }))
        });
        let w = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, Duration::from_millis(100), move || {
                if let Some(c) = w.upgrade() {
                    c.housekeeping();
                }
            });
    }

    // ------------------------------------------------------------------ show / hide

    // ------------------------------------------------------------------ the socket

    fn menu_answer(&self, index: i32) {
        let Some(menu) = self.inner.borrow_mut().menu.take() else {
            return;
        };
        log::info!(
            "casa: menu {menu}: {}",
            if index < 0 {
                "cancelled".into()
            } else {
                format!("item {index}")
            }
        );
        self.ui.screen.casa_set_menu(None);
        self.send(Message::MenuResult { menu, index });
    }

    fn confirm_answer(&self, accepted: bool) {
        let Some(id) = self.inner.borrow_mut().confirm.take() else {
            return;
        };
        let path = self.inner.borrow_mut().confirm_path.take();
        if accepted && let Some(p) = path {
            self.inner.borrow_mut().heavy_opened.insert(p);
        }
        log::info!(
            "casa: heavy view {}",
            if accepted { "opened" } else { "not opened" }
        );
        self.ui.screen.casa_set_confirm(None);
        self.send(Message::ConfirmResult { id, accepted });
    }

    // ------------------------------------------------------------------ frames

    // ------------------------------------------------------------------ touch

    /// The sign on the home button (catching up, Home Assistant lost): from the housekeeping,
    /// every 100 ms while the view is shown; the arc turns once in 1.2 s.
    fn update_sync(&self, now: Instant) {
        let down = HA_DOWN.load(Ordering::Relaxed);
        let (sign, time, turn, changed) = {
            let mut i = self.inner.borrow_mut();
            let sign = i.sync.sign(now, !down);
            let time = match sign {
                sync::Sign::Offline => {
                    let seen = HA_LAST_SEEN.load(Ordering::Relaxed);
                    if seen > 0 {
                        crate::ui::screen::local_hm(seen).0
                    } else {
                        String::new()
                    }
                }
                _ => String::new(),
            };
            if sign == sync::Sign::Offline {
                i.offline_since.get_or_insert(now);
            } else {
                i.offline_since = None;
            }
            let turning = match sign {
                sync::Sign::None => false,
                sync::Sign::CatchingUp => true,
                // Not for hours at 10 Hz: the view may stay open with Home Assistant away.
                sync::Sign::Offline => sync::offline_turning(
                    now.saturating_duration_since(i.offline_since.unwrap_or(now)),
                ),
            };
            if turning {
                i.sync_turn = (i.sync_turn + 30.0) % 360.0;
            }
            let changed = i.sync_shown != (sign, time.clone());
            if changed {
                log::info!(event = "casa_sync", sign = sign.name(); "casa: home button sign {:?}", sign);
                i.sync_shown = (sign, time.clone());
            }
            (sign, time, i.sync_turn, changed || turning)
        };
        if changed {
            self.ui.screen.casa_set_sync(sign.name(), &time, turn);
        }
    }

    /// The home button and the indicator bar: shown or not (the property set only on a change).
    fn update_controls(&self, now: Instant) {
        let shown = {
            let mut i = self.inner.borrow_mut();
            let shown = i.visible
                && (i.drag.is_some()
                    || i.controls.shown(now)
                    || i.sync_shown.0 != sync::Sign::None);
            if shown == i.controls_shown {
                return;
            }
            i.controls_shown = shown;
            shown
        };
        self.ui.screen.casa_set_controls(shown);
    }

    // ------------------------------------------------------------------ every 100 ms

    pub(in crate::ui) fn housekeeping(&self) {
        if HOME_REQUESTED.swap(false, Ordering::Relaxed) {
            self.ui.home_sound();
            self.close("volume keys together");
        }
        if LOGIN_REQUESTED.swap(false, Ordering::Relaxed) {
            self.login_again();
        }
        if OPEN_REQUESTED.swap(false, Ordering::Relaxed) {
            self.inner.borrow_mut().open_wanted = Some(Instant::now());
        }
        if let Some(view) = take_view_request() {
            match view_path(&view, &self.cfg.path) {
                Some(path) => {
                    let mut i = self.inner.borrow_mut();
                    i.view_wanted = Some(path);
                    i.open_wanted = Some(Instant::now());
                }
                None => log::warn!(event = "casa_view"; "casa: not a view to open: {view:?}"),
            }
        }
        let open_now = {
            let i = self.inner.borrow();
            i.open_wanted
                .is_some_and(|t| i.conn.is_some() || t.elapsed() >= Duration::from_secs(12))
        };
        if open_now {
            self.inner.borrow_mut().open_wanted = None;
            if !self.ui.view_may_open() {
                // Waiting for the PIN: nothing is loaded meanwhile.
                self.inner.borrow_mut().view_wanted = None;
                return;
            }
            // From the setup page straight to Home Assistant; the home is under it on the way back.
            if self.ui.screen.get_page() == "setup" {
                self.ui.screen.set_page("home");
            }
            let view = self.inner.borrow_mut().view_wanted.take();
            if let Some(path) = view {
                self.go_to(&path);
            }
            self.open();
        }
        self.flush();
        if self
            .inner
            .borrow()
            .warming
            .is_some_and(|t| t.elapsed() >= WARM_MAX)
        {
            self.end_warm("not ready in time");
        }
        let now = Instant::now();
        let (visible, last_touch, hidden_since) = {
            let i = self.inner.borrow();
            (i.visible, i.last_touch, i.hidden_since)
        };
        let note_over = self.inner.borrow().note_until.is_some_and(|t| now >= t);
        if note_over {
            self.inner.borrow_mut().note_until = None;
            self.ui.screen.casa_set_note("");
        }
        let phase = self.ui.phase();
        if !visible {
            // Back home after a long answer or a ringing timer: the view comes back.
            let reopen = COMING_BACK.get();
            if reopen && matches!(phase, Phase::Home | Phase::Offline) && !self.ui.noticing() {
                COMING_BACK.set(false);
                if !self.ui.view_allowed() {
                    // Locked in the meantime: it does not come back by itself, nor ask.
                    return;
                }
                log::info!("casa: shown again after {}", "a conversation or a timer");
                self.open();
                return;
            }
            if reopen && !phase.in_conversation() && phase != Phase::Ringing {
                COMING_BACK.set(false);
            }
        }
        if visible && !self.ui.view_allowed() {
            self.close("locked");
            return;
        }
        if visible {
            self.update_sync(now);
            self.update_controls(now);
            // A frame kept back by the cap, now due.
            let due = {
                let i = self.inner.borrow();
                i.in_flight.is_none() && i.pending.is_some() && !self.throttled(&i, now)
            };
            if due {
                // Taken first: inside an `if let` the borrow would last until after `set_frame`.
                let kept = self.inner.borrow_mut().pending.take();
                if let Some(f) = kept {
                    self.set_frame(f);
                }
            }
            // "Okay Alfred" over the view: the bar (companion.slint); a long answer or a ringing
            // timer takes Alfred's layout, and the view comes back afterwards.
            let takeover = phase == Phase::Ringing
                || (phase == Phase::Speaking && self.ui.long_answer())
                || (matches!(phase, Phase::Home | Phase::Offline) && self.ui.noticing());
            if takeover {
                self.close(TAKEOVER);
                COMING_BACK.set(true);
            } else if phase.in_conversation() || phase == Phase::Error {
                // Nobody touches the page while talking: not "left alone".
                self.inner.borrow_mut().last_touch = now;
            } else if self.cfg.idle_return_seconds > 0.0
                && now.duration_since(last_touch).as_secs_f32() >= self.cfg.idle_return_seconds
            {
                self.close("nobody touched it");
            }
            return;
        }
        if self.cfg.freeze_after_seconds <= 0.0 {
            return;
        }
        let hidden = now.duration_since(hidden_since).as_secs_f32();
        let mut i = self.inner.borrow_mut();
        // Not while the page loads or the preload draws it (it would load on show), unless it
        // never finishes.
        let settled = (i.status != Status::Loading && i.warming.is_none())
            || hidden >= 3.0 * self.cfg.freeze_after_seconds;
        let Some(c) = i.conn.as_mut() else { return };
        if hidden < self.cfg.freeze_after_seconds || !settled || !c.out.is_empty() {
            return;
        }
        if c.pausable {
            // Only the web process stops: the network process keeps the page's WebSocket to Home
            // Assistant open (it answers HA's pings), so the dashboard is there at once when shown.
            // A frozen cgroup lost it: "Connection lost" and the whole dashboard drawn again.
            if !c.paused {
                c.paused = true;
                drop(i);
                self.send(Message::Pause);
                log::info!(event = "casa_paused", hidden_s = hidden as f64; "web view: web process paused after {hidden:.0} s hidden");
            }
        } else if c.freezer.usable() && !c.freezer.frozen() && c.freezer.freeze() {
            log::info!(event = "casa_frozen", hidden_s = hidden as f64; "web view: helper frozen after {hidden:.0} s hidden");
        }
    }
}

/// Where the user left the home button (settings.toml), or the default; the board's home
/// button rests there too.
pub(crate) fn saved_place(state_dir: &Path) -> controls::Place {
    crate::settings::Settings::in_dir(state_dir)
        .casa_home_button()
        .and_then(|(edge, offset)| {
            Some(controls::Place {
                edge: controls::Edge::from_name(&edge)?,
                offset,
            })
        })
        .map(controls::Place::clamped)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::helper::queue;
    use super::*;

    /// A frame kept back while someone speaks over the view, then due: it is drawn. The program
    /// stopped here, with the frame taken from inside the same borrow.
    #[test]
    fn a_frame_kept_back_is_drawn() {
        let (ui, dir) = crate::ui::screen::tests::headless_ui("casa-kept-frame");
        let casa = Casa::new(
            ui,
            WebOptions {
                cfg: WebCfg {
                    governor: String::new(),
                    ..Default::default()
                },
                locales: locale::repo_locales(),
                language: "en".into(),
                state_dir: dir,
                gpu: false,
                page: String::new(),
            },
        );
        let now = Instant::now();
        {
            let mut i = casa.inner.borrow_mut();
            i.visible = true;
            i.pending = Some(Shown {
                buffer: 1,
                seq: 1,
                received: now,
                answered: true,
                dropped: false,
            });
        }
        casa.housekeeping();
        let i = casa.inner.borrow();
        assert!(i.pending.is_none());
        assert!(i.frame_set_at >= now);
    }

    #[test]
    fn views_of_the_brain() {
        use crate::brain_link::View;
        let p = |s: &str| View::Path(s.into());
        let cam = |s: &str| View::Camera(s.into());
        assert_eq!(
            view_path(&p("/lovelace/energy"), "/lovelace/0").as_deref(),
            Some("/lovelace/energy")
        );
        assert_eq!(view_path(&p("lovelace"), "/lovelace/0"), None);
        assert_eq!(view_path(&p("//evil.example/x"), "/lovelace/0"), None);
        assert_eq!(view_path(&p("/a\nb"), "/lovelace/0"), None);
        assert_eq!(
            view_path(&cam("camera.front_door"), "/lovelace/0").as_deref(),
            Some("/lovelace/0?more-info-entity-id=camera.front_door")
        );
        assert_eq!(
            view_path(&cam("camera.door"), "/dashboard-x/home?kiosk#top").as_deref(),
            Some("/dashboard-x/home?kiosk&more-info-entity-id=camera.door")
        );
        assert_eq!(view_path(&cam("light.kitchen"), "/lovelace/0"), None);
        assert_eq!(view_path(&cam("camera.a&b=c"), "/lovelace/0"), None);
        assert_eq!(view_path(&cam("camera."), "/lovelace/0"), None);
    }

    #[test]
    fn navigation_in_place() {
        let u = navigate_url("/lovelace/0?more-info-entity-id=camera.door");
        assert_eq!(
            u,
            "javascript:history.pushState(null,'',%22/lovelace/0?more-info-entity-id=camera.door%22);%0A\
             window.dispatchEvent(new%20CustomEvent('location-changed',{detail:{replace:false}}));%0Avoid%200"
        );
        // A quote in the path stays inside the string.
        assert!(navigate_url("/a\"b").contains("%22/a%5C%22b%22"));
    }

    #[test]
    fn scripts_become_javascript_urls() {
        let u = javascript_url("// a comment\nlet a = 1 % 2;\n  f(\"x\");\n");
        assert_eq!(
            u,
            "javascript:let%20a%20=%201%20%25%202;%0Af(%22x%22);%0Avoid%200"
        );
        assert!(!javascript_url(OFFSCREEN_JS).contains(' '));
    }

    #[test]
    fn origin_and_tokens() {
        assert_eq!(
            origin("http://ha.example:8123/lovelace/0").as_deref(),
            Some("http://ha.example:8123")
        );
        assert_eq!(
            origin("https://ha.example").as_deref(),
            Some("https://ha.example")
        );
        assert_eq!(origin("ftp://x/y"), None);
        assert_eq!(origin("http:///x"), None);
        let j: serde_json::Value =
            serde_json::from_str(&hass_tokens("http://ha.example:8123/x", " abc\n").unwrap())
                .unwrap();
        assert_eq!(j["access_token"], "abc");
        assert_eq!(j["hassUrl"], "http://ha.example:8123");
        assert_eq!(j["clientId"], "http://ha.example:8123/");
        assert!(hass_tokens("http://ha.example", "  ").is_err());
        assert!(hass_tokens("", "abc").is_err());
        let t = crate::ha::auth::Tokens {
            hass_url: "http://ha.example:8123".into(),
            client_id: "http://192.0.2.5:8124/".into(),
            access_token: "A".into(),
            refresh_token: "R".into(),
            expires_at: crate::ha::auth::now_secs() + 1000,
        };
        let j: serde_json::Value =
            serde_json::from_str(&linked_hass_tokens("http://ha.example:8123/", &t).unwrap())
                .unwrap();
        assert_eq!(j["clientId"], "http://192.0.2.5:8124/");
        assert_eq!(j["refresh_token"], "R");
        assert_eq!(j["expires"], t.expires_at * 1000);
        assert!(j["expires_in"].as_u64().unwrap() <= 1000);
        assert_eq!(
            page_url("http://ha.example:8123/", "/lovelace/0").as_deref(),
            Some("http://ha.example:8123/lovelace/0")
        );
        assert_eq!(page_url("", "/lovelace/0"), None);
    }

    #[test]
    fn config_checks() {
        let mut c = WebCfg::default();
        assert!(c.validate().is_ok());
        c.scale = 9.0;
        assert!(c.validate().is_err());
        c.scale = 1.0;
        c.heavy_views = vec!["dashboard".into()];
        assert!(c.validate().is_err());
        c.heavy_views = vec!["/dashboard-3d".into()];
        assert!(c.validate().is_ok());
        let ha = crate::config::HomeAssistantCfg {
            url: "http://ha.example:8123".into(),
            ..Default::default()
        };
        c.enabled = false;
        assert!(
            url_line(&ha, &c).is_err(),
            "home-companion-web.service's ExecCondition"
        );
        c.enabled = true;
        assert_eq!(
            url_line(&ha, &c).as_deref(),
            Ok("http://ha.example:8123/lovelace/0")
        );
        // Not preloaded: the helper waits on a tiny page of the same origin.
        c.preload = false;
        assert_eq!(
            url_line(&ha, &c).as_deref(),
            Ok("http://ha.example:8123/robots.txt")
        );
        c.preload = true;
        c.path = "lovelace/0".into();
        assert!(c.validate().is_err());
        c.path = "/lovelace/0".into();
        c.home_button_seconds = 0.0;
        assert!(c.validate().is_ok());
        c.home_button_seconds = -1.0;
        assert!(c.validate().is_err());
        c.home_button_seconds = f32::NAN;
        assert!(c.validate().is_err());
    }

    #[test]
    fn queued_motions_collapse() {
        let t = |kind, y| {
            Message::Touch(proto::Touch {
                kind,
                id: 0,
                x: 1.0,
                y,
                time_ns: 0,
            })
        };
        let mut q = VecDeque::new();
        queue(&mut q, t(WebTouch::Down, 1.0));
        queue(&mut q, t(WebTouch::Motion, 2.0));
        queue(&mut q, t(WebTouch::Motion, 3.0));
        queue(&mut q, t(WebTouch::Up, 3.0));
        assert_eq!(q.len(), 3);
        assert_eq!(q[1], t(WebTouch::Motion, 3.0));
    }
}
