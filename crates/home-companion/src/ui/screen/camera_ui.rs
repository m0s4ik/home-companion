// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The camera page, the photos and the album.

use super::*;

impl<S: Screen> Ui<S> {
    /// The camera and its photos by touch.
    pub(super) fn wire_camera(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_photo_delete(move || {
            if let Some(ui) = ui.upgrade() {
                ui.photo_delete();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_camera_shoot(move || {
            if let Some(ui) = ui.upgrade() {
                ui.camera_countdown();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_photo_open(move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.photo_open(i);
            }
        });
    }

    /// The camera tile: a photo in a thread (about 2 s), then shown over everything for
    /// [`SHOT_SHOWN`] in the camera's frame and kept in `<state>/photos` (Andrea, 2026-11-15).
    fn take_photo(self: &Rc<Self>) {
        if !self.camera || self.photo_rx.borrow().is_some() {
            return;
        }
        // The cover may have closed since the tiles were drawn: no black photo.
        if super::super::camera::lens_covered() == Some(true) {
            self.refresh_control();
            return;
        }
        let Some(dir) = self.opts.state_dir.as_ref().map(|d| d.join("photos")) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                let r = super::super::camera::capture(&dir)
                    .and_then(|p| super::super::camera::preview(&p, 880, 660));
                let _ = tx.send(r);
            });
        if let Err(e) = spawned {
            log::warn!(event = "camera_photo"; "camera: {e}");
            return;
        }
        *self.photo_rx.borrow_mut() = Some(rx);
        log::info!(event = "camera_photo"; "camera: taking a photo");
        self.refresh_control();
        let ui = Rc::downgrade(self);
        self.photo_timer
            .start(TimerMode::Repeated, Duration::from_millis(100), move || {
                if let Some(ui) = ui.upgrade() {
                    ui.photo_poll();
                }
            });
    }

    fn photo_poll(self: &Rc<Self>) {
        let got = match self.photo_rx.borrow().as_ref().map(|r| r.try_recv()) {
            Some(Ok(r)) => r,
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            _ => Err("the camera thread ended".into()),
        };
        *self.photo_rx.borrow_mut() = None;
        self.photo_timer.stop();
        self.refresh_control();
        self.wake(WakeSource::Touch);
        let l = self.locale.borrow();
        let (img, caption) = match got {
            Ok(buf) => {
                let hm = local_hm(self.now() as i64).0;
                (
                    Some(Image::from_rgba8(buf)),
                    l.text("photo_saved").replace("{t}", &hm),
                )
            }
            Err(e) => {
                log::warn!(event = "camera_photo"; "camera: {e}");
                (None, l.text("photo_failed").to_string())
            }
        };
        drop(l);
        self.screen.set_control_open(false);
        // Shown where the mirror was, the same frame (Andrea, 2026-11-15), then the mirror again.
        self.screen.set_camera_caption(&caption);
        match img {
            Some(img) => self.screen.set_camera(Some(img), "photo", ""),
            None => self.screen.set_camera(None, "failed", ""),
        }
        let ui = Rc::downgrade(self);
        self.photo_timer
            .start(TimerMode::SingleShot, SHOT_SHOWN, move || {
                if let Some(ui) = ui.upgrade()
                    && ui.screen.get_page() == "camera"
                {
                    ui.camera_start();
                }
            });
    }

    /// The camera page (the control center's tile, "fammi una foto" with `countdown`).
    pub fn open_camera(self: &Rc<Self>, countdown: bool) {
        if !self.camera {
            return;
        }
        self.wake(WakeSource::Touch);
        self.screen.set_control_open(false);
        if self.screen.get_page() != "camera" {
            self.screen.set_page("camera");
            self.on_page("camera");
        }
        // Not yet: Alfred may still be answering, and the mirror is not on. camera_tick starts it
        // when both are true (Andrea, 2026-11-15: always see yourself first, always able to stop).
        self.cam_count_wanted.set(countdown);
    }

    /// The live picture on (or the cover's notice), with the page's timer.
    pub(super) fn camera_start(self: &Rc<Self>) {
        self.cam_used.set(Instant::now());
        if self.cam_live.borrow().is_none() {
            if super::super::camera::lens_covered() == Some(true) {
                self.screen.set_camera(None, "covered", "");
            } else {
                match super::super::camera::Live::start() {
                    Ok(l) => {
                        *self.cam_live.borrow_mut() = Some(l);
                        self.screen.set_camera(None, "starting", "");
                    }
                    Err(e) => {
                        log::warn!(event = "camera_live"; "camera: {e}");
                        self.screen.set_camera(None, "starting", "");
                    }
                }
            }
        }
        let ui = Rc::downgrade(self);
        self.cam_timer
            .start(TimerMode::Repeated, Duration::from_millis(66), move || {
                if let Some(ui) = ui.upgrade() {
                    ui.camera_tick();
                }
            });
    }

    pub(super) fn camera_stop(&self) {
        self.cam_timer.stop();
        self.cam_count.set(None);
        self.cam_count_wanted.set(false);
        if self.cam_live.borrow_mut().take().is_some() {
            self.cam_seq.set(0);
        }
    }

    /// Shoot (the button, or the voice): 3, 2, 1, then the photo. Pressed again during the
    /// countdown (the button says Cancel then): no photo.
    pub(super) fn camera_countdown(self: &Rc<Self>) {
        if self.cam_count.get().is_some() {
            log::info!(event = "camera_photo"; "camera: countdown cancelled");
            self.cam_count.set(None);
            self.cam_used.set(Instant::now());
            return;
        }
        if self.photo_rx.borrow().is_some() {
            return;
        }
        self.cam_used.set(Instant::now());
        self.cam_count.set(Some((Instant::now(), COUNTDOWN + 1)));
    }

    /// 15 times a second while the page is there: the newest frame, the countdown, the cover.
    fn camera_tick(self: &Rc<Self>) {
        if self.screen.get_page() != "camera" {
            self.camera_stop();
            return;
        }
        let now = Instant::now();
        // A countdown asked by voice: once the conversation is over and the mirror has been on a
        // second.
        if self.cam_count_wanted.get()
            && matches!(self.view.get(), Phase::Home | Phase::Offline)
            && self.cam_seq.get() >= 12
        {
            self.cam_count_wanted.set(false);
            self.camera_countdown();
        }
        // The countdown: a number and a tick each second, then the photo.
        let mut count = String::new();
        if let Some((t0, last)) = self.cam_count.get() {
            let gone = now.duration_since(t0).as_secs();
            if gone >= COUNTDOWN {
                self.cam_count.set(None);
                self.camera_shoot();
                return;
            }
            let n = COUNTDOWN - gone;
            if n != last {
                self.cam_count.set(Some((t0, n)));
                self.send(UiEvent::CountdownTick);
            }
            count = n.to_string();
        }
        // The cover, once a second: closed, the live picture stops; opened, it starts.
        if self.cam_seq.get() % 15 == 0 || self.cam_live.borrow().is_none() {
            let covered = super::super::camera::lens_covered() == Some(true);
            if covered && self.cam_live.borrow().is_some() {
                self.cam_live.borrow_mut().take();
                self.cam_count.set(None);
            }
            if covered {
                self.screen.set_camera(None, "covered", "");
                self.cam_seq.set(self.cam_seq.get() + 1);
                return;
            }
            if self.cam_live.borrow().is_none() {
                self.cam_seq.set(0);
                if let Ok(l) = super::super::camera::Live::start() {
                    *self.cam_live.borrow_mut() = Some(l);
                }
                self.screen.set_camera(None, "starting", &count);
                return;
            }
        }
        let frame = self
            .cam_live
            .borrow()
            .as_ref()
            .and_then(|l| l.frame(self.cam_seq.get()));
        match frame {
            Some((n, buf)) => {
                self.cam_seq.set(n);
                self.screen
                    .set_camera(Some(Image::from_rgba8(buf)), "live", &count);
            }
            None if self.cam_seq.get() == 0 => self.screen.set_camera(None, "starting", &count),
            None => self.screen.set_camera(None, "live", &count),
        }
        // Left alone: home (the camera off).
        if self.cam_count.get().is_none() && now.duration_since(self.cam_used.get()) >= CAMERA_IDLE
        {
            log::info!(event = "camera_live"; "camera: page left alone, home");
            self.camera_stop();
            self.screen.set_page("home");
            self.on_page("home");
        }
    }

    /// The photo itself: the live picture stops (the camera is one), a flash, the full-size
    /// photo in its thread, then it is shown (photo_poll) and the live picture comes back.
    fn camera_shoot(self: &Rc<Self>) {
        self.cam_live.borrow_mut().take();
        self.cam_seq.set(0);
        self.cam_timer.stop();
        self.screen.set_camera(None, "taking", "");
        self.take_photo();
    }

    /// The gallery: the photos listed now, their thumbnails decoded in a thread.
    pub(super) fn refresh_photos(self: &Rc<Self>) {
        let Some(dir) = self.opts.state_dir.as_ref().map(|d| d.join("photos")) else {
            return;
        };
        let list = super::super::camera::photos(&dir);
        *self.gallery.borrow_mut() = list.clone();
        self.screen.set_photo_thumbs(Vec::new());
        if list.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                let thumbs = list
                    .iter()
                    .map(|p| {
                        super::super::camera::preview(p, 256, 192)
                            .unwrap_or_else(|_| SharedPixelBuffer::new(1, 1))
                    })
                    .collect();
                let _ = tx.send(thumbs);
            });
        if spawned.is_err() {
            return;
        }
        *self.thumbs_rx.borrow_mut() = Some(rx);
        let ui = Rc::downgrade(self);
        Timer::single_shot(Duration::from_millis(100), move || {
            if let Some(ui) = ui.upgrade() {
                ui.thumbs_poll();
            }
        });
    }

    fn thumbs_poll(self: &Rc<Self>) {
        let got = match self.thumbs_rx.borrow().as_ref().map(|r| r.try_recv()) {
            Some(Ok(t)) => Some(t),
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => None,
            _ => {
                self.thumbs_rx.borrow_mut().take();
                return;
            }
        };
        match got {
            Some(t) => {
                self.thumbs_rx.borrow_mut().take();
                self.screen
                    .set_photo_thumbs(t.into_iter().map(Image::from_rgba8).collect());
            }
            None => {
                let ui = Rc::downgrade(self);
                Timer::single_shot(Duration::from_millis(100), move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.thumbs_poll();
                    }
                });
            }
        }
    }

    /// One photo of the gallery on its page, with Delete.
    pub(super) fn photo_open(self: &Rc<Self>, i: usize) {
        let Some(p) = self.gallery.borrow().get(i).cloned() else {
            return;
        };
        let Ok(buf) = super::super::camera::preview(&p, 880, 660) else {
            return;
        };
        let caption = p
            .file_stem()
            .map(|s| photo_caption(&s.to_string_lossy()))
            .unwrap_or_default();
        *self.viewing.borrow_mut() = Some(p);
        self.screen.set_photo(Image::from_rgba8(buf), &caption);
        self.screen.set_page("photo");
    }

    pub(super) fn photo_delete(self: &Rc<Self>) {
        if let Some(p) = self.viewing.borrow_mut().take() {
            match std::fs::remove_file(&p) {
                Ok(()) => log::info!(event = "camera_photo"; "camera: {} deleted", p.display()),
                Err(e) => log::warn!(event = "camera_photo"; "camera: {}: {e}", p.display()),
            }
        }
        self.screen.set_page("photos");
        self.on_page("photos");
    }
}

/// "15/11 · 13:56" of a photo's name ("photo-20261115-135638").
fn photo_caption(stem: &str) -> String {
    let d = stem.strip_prefix("photo-").unwrap_or(stem);
    match (d.get(6..8), d.get(4..6), d.get(9..11), d.get(11..13)) {
        (Some(day), Some(mon), Some(h), Some(m)) => format!("{day}/{mon} · {h}:{m}"),
        _ => String::new(),
    }
}

/// The camera page goes home after this long without a touch or a photo.
pub const CAMERA_IDLE: Duration = Duration::from_secs(120);

/// The countdown before a photo (seconds).
pub const COUNTDOWN: u64 = 3;

/// How long the photo just taken stays in the camera's frame before the mirror comes back.
pub const SHOT_SHOWN: Duration = Duration::from_secs(4);
