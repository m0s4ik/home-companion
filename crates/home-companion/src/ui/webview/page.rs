// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The view opened, closed, slid in and out, and the page it loads.

use super::*;

impl<S: Screen> Casa<S> {
    pub(super) fn apply_labels(&self) {
        let i = self.inner.borrow();
        let offline = if i.gpu {
            &i.labels.offline
        } else {
            &i.labels.no_gpu
        };
        self.ui.screen.casa_set_labels(&i.labels, offline);
    }

    /// The language may have been changed on screen since the last opening.
    fn refresh_language(&self) {
        let lang = crate::settings::Settings::in_dir(&self.state_dir).language();
        let Some(lang) = lang else { return };
        if lang == self.inner.borrow().language {
            return;
        }
        if let Ok(t) = locale::load_or_english(&self.locales, &lang) {
            let mut i = self.inner.borrow_mut();
            i.labels = Labels::of(&t, &self.ui.character_name());
            i.language = lang;
        }
        self.apply_labels();
    }

    pub(super) fn show_status(&self) {
        let i = self.inner.borrow();
        let s = match i.status {
            Status::Ok => "ok",
            Status::Loading => "loading",
            Status::Error => "error",
            Status::Offline => "offline",
        };
        self.ui.screen.casa_set_status(s, i.progress, &i.message);
    }

    /// The preload is over (the page is ready, or WARM_MAX ran out): hidden again for the helper,
    /// unless the view is on the screen meanwhile.
    pub(super) fn end_warm(&self, why: &str) {
        let (since, visible) = {
            let mut i = self.inner.borrow_mut();
            (i.warming.take(), i.visible)
        };
        if let Some(t) = since {
            log::info!(event = "casa_warm", seconds = t.elapsed().as_secs_f64(); "casa: preload over ({why}) after {:.1} s", t.elapsed().as_secs_f64());
            if !visible {
                self.send(Message::Hide);
            }
        }
    }

    /// The first opening with a helper waiting on the idle page: the dashboard now.
    pub(super) fn load_page(&self) {
        let first = {
            let mut i = self.inner.borrow_mut();
            let first = !i.page_loaded && i.conn.is_some();
            if first {
                i.page_loaded = true;
                i.status = Status::Loading;
                i.progress = 0.0;
                i.message.clear();
            }
            first
        };
        if first {
            log::info!(event = "casa_load"; "casa: loading the dashboard (first opening)");
            self.send(Message::Load {
                url: self.page.clone(),
            });
            self.show_status();
        }
    }

    /// The page at `path` of the frontend (a view asked by the brain): moved there in place
    /// when the dashboard is loaded, else loaded there (the first opening without a preload).
    pub(super) fn go_to(&self, path: &str) {
        let (loaded, connected) = {
            let i = self.inner.borrow();
            (i.page_loaded, i.conn.is_some())
        };
        if !connected {
            log::warn!(event = "casa_view", path = path; "casa: no helper for the view {path}");
            return;
        }
        log::info!(event = "casa_view", path = path, loaded = loaded; "casa: to {path}");
        if loaded {
            self.send(Message::Load {
                url: navigate_url(path),
            });
        } else {
            let Some(url) = page_url(&self.page, path) else {
                return;
            };
            {
                let mut i = self.inner.borrow_mut();
                i.page_loaded = true;
                i.status = Status::Loading;
                i.progress = 0.0;
                i.message.clear();
            }
            self.send(Message::Load { url });
            self.show_status();
        }
        self.inner.borrow_mut().navigated = true;
    }

    /// The "Home Assistant" button. With the device held to its room the PIN comes first
    /// (screen/room_lock_ui.rs), then this again.
    pub fn open(&self) {
        if self.inner.borrow().visible || !self.ui.view_may_open() {
            return;
        }
        self.refresh_language();
        let now = Instant::now();
        let (hidden_for, was_paused) = {
            let mut i = self.inner.borrow_mut();
            i.visible = true;
            i.show_at = Some(now);
            i.last_touch = now;
            i.swipe.reset();
            i.target = Target::None;
            i.drag = None;
            // Where the user left it, on the board too.
            i.place = saved_place(&self.state_dir);
            i.controls.poke(now);
            i.governor.boost();
            let mut was_paused = false;
            if let Some(c) = &mut i.conn {
                c.freezer.thaw();
                was_paused = std::mem::take(&mut c.paused);
            }
            let hidden_for = now.duration_since(i.hidden_since);
            i.sync.shown(now, hidden_for);
            (hidden_for, was_paused)
        };
        VISIBLE.set(true);
        COMING_BACK.set(false);
        log::info!(
            event = "casa_show", hidden_s = hidden_for.as_secs_f64();
            "casa: shown (hidden for {:.0} s)", hidden_for.as_secs_f64()
        );
        if was_paused {
            // `show` resumes the web process too; said first, explicitly.
            self.send(Message::Resume);
        }
        self.send(Message::Show);
        self.load_page();
        // A page that failed while hidden (its 90 s ran out before anyone looked, the dashboard
        // does not finish while it is not drawn): loaded again now, instead of an error.
        if self.inner.borrow().status == Status::Error {
            log::info!(event = "casa_reload", why = "error while hidden"; "casa: reloading the page that failed while hidden");
            {
                let mut i = self.inner.borrow_mut();
                i.status = Status::Loading;
                i.progress = 0.0;
                i.message.clear();
            }
            self.send(Message::Reload);
            self.show_status();
        }
        // The frame kept from before (stale until the page draws a fresh one), at once.
        let stale = {
            let i = self.inner.borrow();
            i.pending
                .or(i.last_shown)
                .filter(|f| i.textures.contains_key(&f.buffer))
        };
        match stale {
            Some(f) => {
                self.inner.borrow_mut().pending = None;
                self.set_frame(Shown {
                    answered: true,
                    ..f
                });
            }
            None => self.clear_frame(),
        }
        self.ui.screen.casa_set_pull(0.0, false);
        self.show_button(None);
        self.update_controls(now);
        // In the way it leaves, backwards: from out of the screen to its place.
        let gone = self.slide_length();
        self.slide(gone, 0.0, false);
        self.ui.screen.casa_set_visible(true);
        // The home underneath: still character, bright backlight (screen.rs reads `visible`).
        self.ui.step();
    }

    /// Back to the home screen.
    pub fn close(&self, why: &str) {
        if !self.inner.borrow().visible {
            return;
        }
        let (menu, confirm, touching, pull) = {
            let mut i = self.inner.borrow_mut();
            let pull = i.swipe.pull();
            i.visible = false;
            i.hidden_since = Instant::now();
            i.governor.restore();
            i.swipe.reset();
            i.controls.reset();
            i.sync.hidden();
            i.sync_shown = (sync::Sign::None, String::new());
            i.drag = None;
            let touching = i.target == Target::Page;
            i.target = Target::None;
            (i.menu.take(), i.confirm.take(), touching, pull)
        };
        self.ui.screen.casa_set_sync("", "", 0.0);
        VISIBLE.set(false);
        log::info!(event = "casa_hide", reason = why; "casa: hidden ({why})");
        if why != TAKEOVER {
            self.ui.view_closed();
        }
        // A view asked by the brain: the dashboard again for the next opening.
        if std::mem::take(&mut self.inner.borrow_mut().navigated) {
            self.send(Message::Load {
                url: navigate_url(&self.cfg.path),
            });
        }
        if touching {
            self.send_touch(WebTouch::Cancel, 0.0, 0.0);
        }
        if let Some(menu) = menu {
            self.send(Message::MenuResult { menu, index: -1 });
        }
        if let Some(id) = confirm {
            self.send(Message::ConfirmResult {
                id,
                accepted: false,
            });
        }
        // Closed before the preload got ready: the helper keeps drawing it (end_warm hides it).
        if self.inner.borrow().warming.is_none() {
            self.send(Message::Hide);
        }
        let s = &self.ui.screen;
        s.casa_set_menu(None);
        s.casa_set_confirm(None);
        // Out the way the swipe pushes it, from where the finger left it; hidden at the end.
        s.casa_set_pull(0.0, false);
        let gone = self.slide_length();
        self.slide(pull, gone, true);
        self.show_button(None);
        self.update_controls(Instant::now());
        self.ui.wake(WakeSource::Touch);
    }

    /// How far the page goes to be out of the screen: across, for the side edges.
    fn slide_length(&self) -> f32 {
        match self.inner.borrow().place.edge {
            controls::Edge::Left | controls::Edge::Right => controls::view_w(),
            controls::Edge::Top | controls::Edge::Bottom => controls::VIEW_H,
        }
    }

    /// The page from `from` to `to` px away (400 ms in pages/casa.slint), then hidden if `hide`. The
    /// start is set at once and the move a frame later, so Slint animates from it.
    fn slide(&self, from: f32, to: f32, hide: bool) {
        let generation = {
            let mut i = self.inner.borrow_mut();
            i.slide_gen = i.slide_gen.wrapping_add(1);
            i.slide_gen
        };
        self.ui.screen.casa_set_slide(from, false);
        let this = self.this.borrow().clone();
        Timer::single_shot(Duration::from_millis(16), move || {
            let Some(c) = this.upgrade() else { return };
            if c.inner.borrow().slide_gen != generation {
                return;
            }
            c.ui.screen.casa_set_slide(to, true);
            if hide {
                let this = Rc::downgrade(&c);
                Timer::single_shot(Duration::from_millis(420), move || {
                    let Some(c) = this.upgrade() else { return };
                    let stale = {
                        let i = c.inner.borrow();
                        i.slide_gen != generation || i.visible
                    };
                    if !stale {
                        c.ui.screen.casa_set_visible(false);
                        c.ui.screen.casa_set_slide(0.0, false);
                    }
                });
            }
        });
    }

    /// A new link: the helper is killed and systemd starts it again with the new tokens (the
    /// view shows "loading" meanwhile and reconnects by itself). With no helper connected, the
    /// next one that starts logs in with them anyway.
    pub(super) fn login_again(&self) {
        let done = match self.inner.borrow().conn.as_ref() {
            Some(c) => c.freezer.kill(),
            None => {
                log::info!("web view: linked; no helper connected, the next one logs in");
                return;
            }
        };
        match done {
            Ok(()) => {
                log::info!(event = "casa_login"; "web view: linked, the helper starts again");
                self.disconnect("starting again with the new link");
            }
            Err(e) => log::warn!(
                event = "casa_login";
                "web view: linked, but the helper cannot start again ({e}): \
                 restart home-companion-web.service for the new tokens"
            ),
        }
    }
}
