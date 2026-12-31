// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A camera of the house on its card on the home and on its page (`"house-camera"`).
//!
//! It is asked for pictures (house_camera.rs) only while one of the two is on the screen: never with
//! the screen off, the clock of the night, a conversation, a ringing alarm or another page over it,
//! nor after it closed. A card nobody touches stops after [`CARD_LIVE`] once the screen is dim. The
//! picture stays in memory only: not in the journal, nor in a screenshot, nor in the browser. While a
//! remote session is on, the card on the home has its words only, and the page is never sent; nothing
//! is as long as a picture is still there ([`Ui::remote_hidden_now`]).

use super::*;
use crate::ha::events::HaCard;
use crate::ha::still::{Cameras, is_camera};
use crate::ui::fit;
use crate::ui::house_camera::{Seen, Subject, Watch};

pub(super) const PAGE: &str = "house-camera";

/// A picture this old says nothing of now: it goes.
const STALE: Duration = Duration::from_secs(5);
/// A card left there for hours does not keep a camera (maybe on a battery) and the network busy: this
/// long after it came, or after the last touch, its picture goes until the screen is woken.
pub(super) const CARD_LIVE: Duration = Duration::from_secs(5 * 60);
/// A refused token is not tried again before this.
const REFUSED_FOR: Duration = Duration::from_secs(5 * 60);
/// The picture's corners (HouseCameraFrame, design/house-camera.slint).
pub(super) const RADIUS: f32 = 16.0;

/// Whose page it is.
#[derive(Debug, Clone, PartialEq)]
enum Of {
    Card(Box<HaCard>),
    /// Asked by voice, on a device without Home Assistant's view.
    Voice(String),
}

/// Without a picture, the page's line under the sign.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Note {
    #[default]
    Waiting,
    Away,
}

#[derive(Default)]
pub(super) struct HouseCameraUi {
    cameras: Option<Cameras>,
    page: Option<Of>,
    /// The camera whose picture has its place on the home ([`cards::pick_n`]).
    pub(super) on_home: Option<String>,
    /// When a card with a camera last came.
    pub(super) came: Option<Instant>,
    pub(super) watch: Option<(Subject, Watch)>,
    /// The picture on the screen, and since when.
    picture: Option<(Image, Instant)>,
    note: Note,
    /// The screen is awake for a remote session (`tick_remote`), on or just over: that says nothing
    /// of somebody in front of it, so the card's own time counts.
    remote_woke: bool,
    pub(super) refused: Option<Instant>,
}

impl<S: Screen> Ui<S> {
    pub(super) fn wire_house_camera(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_house_camera_open(move |i| {
            if let Some(ui) = ui.upgrade()
                && let Some(card) = ui.ha_card_at(i).filter(|c| c.camera.is_some())
            {
                ui.house_camera_page(Of::Card(Box::new(card)));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_house_camera_ok(move || {
            if let Some(ui) = ui.upgrade() {
                ui.house_camera_ok();
            }
        });
    }

    /// Where the pictures come from (None before: the cards show without).
    pub fn set_cameras(&self, c: Cameras) {
        self.house_camera.borrow_mut().cameras = Some(c);
    }

    /// "Show me the front door" where there is no Home Assistant view.
    pub(super) fn house_camera_by_voice(&self, camera: String) {
        if is_camera(&camera) {
            self.wake(WakeSource::Conversation);
            // As a page opened by touch: it stays its minute (PAGE_IDLE).
            self.desk.borrow_mut().touched = Some(Instant::now());
            self.screen.set_control_open(false);
            self.house_camera_page(Of::Voice(camera));
        }
    }

    fn house_camera_page(&self, of: Of) {
        self.house_camera_title(&of);
        self.house_camera.borrow_mut().page = Some(of);
        self.screen.set_page(PAGE);
        self.house_camera_note();
    }

    fn house_camera_title(&self, of: &Of) {
        let l = self.locale.borrow();
        let any = || l.text("house_camera").to_string();
        match of {
            Of::Card(c) => {
                let title = c.title.clone().unwrap_or_else(any);
                // Its buttons are on the home, and stand for the OK; not once one of them did nothing.
                let failed = {
                    let d = self.desk.borrow();
                    let why = d.ha_cards.failed();
                    (d.ha_cards.position(c)).is_some_and(|n| why[n].is_some())
                };
                let ok = failed || c.buttons.is_empty() || !self.card_buttons_shown();
                self.screen.set_house_camera_page(&title, ok);
            }
            Of::Voice(id) => {
                let known = self.ha_catalog.borrow();
                let name = known.iter().find(|e| e.id == *id).map(|e| e.name.clone());
                let name = name.filter(|n| !n.is_empty()).unwrap_or_else(any);
                self.screen.set_house_camera_page(&name, false);
            }
        }
    }

    /// The page's words and OK again, if it is a card's.
    pub(super) fn house_camera_retitle(&self) {
        let page = self.house_camera.borrow().page.clone();
        if let Some(of @ Of::Card(_)) = &page {
            self.house_camera_title(of);
        }
    }

    /// OK on the page: the card's, and back home.
    fn house_camera_ok(&self) {
        let page = self.house_camera.borrow_mut().page.take();
        if let Some(Of::Card(c)) = page {
            let nth = self.desk.borrow().ha_cards.position(&c);
            if let Some(n) = nth {
                self.ha_card_done(n);
            }
        }
        self.screen.set_page("home");
    }

    /// The page follows its card: sent again, its new title and camera; gone (Home Assistant took it
    /// away, its time was up), the home.
    fn house_camera_follow(&self) {
        let here = self.screen.get_page() == PAGE;
        let page = self.house_camera.borrow().page.clone();
        let now = match &page {
            Some(_) if !here => None,
            Some(Of::Card(c)) => {
                let d = self.desk.borrow();
                let card = d.ha_cards.position(c).and_then(|n| d.ha_cards.nth(n));
                card.filter(|c| c.camera.is_some())
                    .map(|c| Of::Card(Box::new(c.clone())))
            }
            other => other.clone(),
        };
        if now != page {
            if let Some(of) = &now {
                self.house_camera_title(of);
            }
            self.house_camera.borrow_mut().page = now.clone();
        }
        if here && now.is_none() {
            self.screen.set_page("home");
        }
    }

    /// The camera on the screen now, if any, and its frame's size on the panel.
    pub(super) fn house_camera_seen(&self, now: Instant) -> Option<Subject> {
        let covered = !matches!(self.view.get(), Phase::Home | Phase::Offline)
            || self.noticing()
            || self.screen.get_control_open()
            || !self.screen.get_dialog().is_empty()
            || crate::ui::webview::visible()
            || self.desk.borrow().night_shown;
        let awake = {
            let m = self.motion.borrow();
            if covered || m.awake.is_asleep() || m.loading_until.is_some() {
                return None;
            }
            m.awake.is_awake(now)
        };
        let h = self.house_camera.borrow();
        let recent = |t: Option<Instant>, d| t.is_some_and(|t| now.duration_since(t) < d);
        if h.cameras.is_none() || !self.ha_linked.get() || recent(h.refused, REFUSED_FOR) {
            return None;
        }
        let at = self.screen.get_page();
        let camera = match (at.as_str(), &h.page) {
            ("home", _) if self.remote_on_now() => return None,
            ("home", _) => {
                let used = h.came.max(self.desk.borrow().touched);
                h.on_home
                    .clone()
                    .filter(|_| awake && !h.remote_woke || recent(used, CARD_LIVE))?
            }
            (PAGE, Some(Of::Card(c))) => c.camera.clone()?,
            (PAGE, Some(Of::Voice(c))) => c.clone(),
            _ => return None,
        };
        let (w, h) = self.screen.house_camera_frame(at == PAGE);
        Some(Subject {
            camera,
            size: (fit::pixels(w), fit::pixels(h)),
            radius: RADIUS * fit::scale(),
        })
    }

    /// Every round of the screen's loop: a camera is asked while it is seen, its newest picture shown.
    pub(super) fn poll_house_camera(&self) {
        let nothing = {
            let h = self.house_camera.borrow();
            h.page.is_none() && h.on_home.is_none() && h.watch.is_none() && h.picture.is_none()
        };
        if self.opts.demo.is_some() || nothing && self.screen.get_page() != PAGE {
            return;
        }
        let now = Instant::now();
        self.house_camera_follow();
        {
            let awake = self.motion.borrow().awake.is_awake(now);
            let mut h = self.house_camera.borrow_mut();
            h.remote_woke = self.remote_on_now() || h.remote_woke && awake;
        }
        let seen = self.house_camera_seen(now);
        let new = {
            let mut h = self.house_camera.borrow_mut();
            let h = &mut *h;
            let was = h.watch.as_ref().map(|(s, _)| s);
            if was != seen.as_ref() {
                // From the card to its page: the small picture until the large one comes.
                let same = was.map(|s| &s.camera) == seen.as_ref().map(|s| &s.camera);
                h.watch = None;
                if !same || seen.is_none() {
                    h.picture = None;
                    h.note = Note::Waiting;
                    self.screen.set_house_camera(None, "");
                }
                if let (Some(s), Some(c)) = (seen, &h.cameras) {
                    log::info!(event = "house_camera"; "{}: on the screen", s.camera);
                    match Watch::start(c.clone(), s.clone()) {
                        Ok(w) => h.watch = Some((s, w)),
                        Err(e) => {
                            log::warn!(event = "house_camera"; "camera thread: {e}");
                            h.refused = Some(now);
                        }
                    }
                }
            }
            h.watch.as_ref().and_then(|(_, w)| w.take())
        };
        self.house_camera_show(new, now);
    }

    /// The system suspends: no picture of before is there when it is back (`Instant` stands still
    /// meanwhile, so [`STALE`] would not tell).
    pub(super) fn house_camera_drop(&self) {
        let had = {
            let mut h = self.house_camera.borrow_mut();
            h.watch = None;
            h.note = Note::Waiting;
            h.picture.take().is_some()
        };
        if had {
            self.screen.set_house_camera(None, "");
        }
    }

    fn house_camera_show(&self, new: Option<Seen>, now: Instant) {
        let mut h = self.house_camera.borrow_mut();
        match new {
            Some(Seen::Picture(p)) => {
                let image = Image::from_rgba8(p);
                self.screen.set_house_camera(Some(image.clone()), "");
                h.picture = Some((image, now));
                h.note = Note::Waiting;
                return;
            }
            Some(Seen::Away) => h.note = Note::Away,
            Some(Seen::Refused) => {
                h.note = Note::Away;
                h.refused = Some(now);
            }
            None => {}
        }
        if h.picture
            .take_if(|(_, t)| now.duration_since(*t) >= STALE)
            .is_some()
        {
            self.screen.set_house_camera(None, "");
        }
        drop(h);
        self.house_camera_note();
    }

    /// What the page says without a picture.
    fn house_camera_note(&self) {
        let h = self.house_camera.borrow();
        if h.picture.is_none() && h.page.is_some() {
            let refused = h.refused.is_some_and(|t| t.elapsed() < REFUSED_FOR);
            let key = match h.note {
                Note::Waiting if !refused => "house_camera_waiting",
                _ => "house_camera_away",
            };
            self.screen
                .set_house_camera(None, self.locale.borrow().text(key));
        }
    }

    /// A picture of the house is on the screen.
    pub(super) fn house_camera_shown(&self) -> bool {
        self.house_camera.borrow().picture.is_some()
    }

    /// The screen as PNG, without the picture of the house: that is never written.
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let picture = self.house_camera.borrow().picture.clone();
        if picture.is_some() {
            self.screen.set_house_camera(None, "");
        }
        let saved = save_png(&self.screen, path);
        if let Some((image, _)) = picture {
            self.screen.set_house_camera(Some(image), "");
        }
        saved
    }
}
