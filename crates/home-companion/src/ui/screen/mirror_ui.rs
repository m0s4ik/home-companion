// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a phone sends: the mirrored screen, and the music with its cover.

use super::*;

impl<S: Screen> Ui<S> {
    /// The mirrored screen and the music by touch.
    pub(super) fn wire_mirror(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_mirror_poked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.poke_mirror();
            }
        });
        let tx = self.core.clone();
        self.screen.on_music_toggle(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicToggle));
        });
        let tx = self.core.clone();
        self.screen.on_music_timer(move |m| {
            let minutes = u32::try_from(m).ok().filter(|m| *m > 0);
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicTimer(minutes)));
        });
        let tx = self.core.clone();
        self.screen.on_music_next(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicNext));
        });
        let tx = self.core.clone();
        self.screen.on_mirror_stop(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MirrorStop));
        });
        let tx = self.core.clone();
        self.screen.on_music_previous(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicPrevious));
        });
    }

    /// The music's timer on the Radio and Music pages.
    pub(super) fn show_music_timer(&self, t: Option<crate::core::MusicOff>) {
        let text = self.locale.borrow().text("music_off_in").to_string();
        let (minutes, left) = t.map_or((0, 0), |t| (t.minutes, t.left));
        self.screen
            .set_music_timer(minutes as i32, &text.replace("{n}", &left.to_string()));
    }

    /// The controls over the mirrored screen: shown now, hidden [`MIRROR_CHROME`] after the
    /// last touch (the demos keep them).
    pub(super) fn poke_mirror(&self) {
        self.screen.set_mirror_chrome(true);
        if self.opts.demo.is_some() {
            return;
        }
        let ui = self.this.borrow().clone();
        self.mirror_timer
            .start(TimerMode::SingleShot, MIRROR_CHROME, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_mirror_chrome(false);
                }
            });
    }

    /// Applies a command of the core (ignored in demo mode, except screenshots).
    /// Takes the mirrored screen's waiting frames (every UI tick while a sender mirrors): the
    /// newest is shown; a new size (the sender rotated) lays the page out again.
    pub fn poll_mirror(&self) {
        let stuck = self
            .mirror
            .borrow()
            .as_ref()
            .is_some_and(|m| m.stuck(MIRROR_NO_FRAME));
        if stuck {
            log::warn!(event = "mirror", state = "stuck"; "mirroring: no frame in {} s, the session is closed (the sender can start again)", MIRROR_NO_FRAME.as_secs());
            if let Some(mut m) = self.mirror.borrow_mut().take() {
                m.disconnect("no frame");
            }
            let _ = self.core.send(CoreEvent::Ui(UiEvent::MirrorStop));
            return;
        }
        let frame = self.mirror.borrow_mut().as_mut().and_then(|m| m.poll());
        let Some((img, w, h)) = frame else { return };
        let info = self.desk.borrow().mirror.clone();
        if let Some(i) = info.filter(|i| (i.width, i.height) != (w, h)) {
            self.set_mirror(Some(MirrorInfo {
                width: w,
                height: h,
                ..i
            }));
        }
        self.screen.set_mirror_frame(img);
    }

    /// A screen-mirroring session started, changed size or ended (UiCommand::Mirror): the page
    /// opens over what was on screen (Home Assistant's view and the control center close), and
    /// closes back to it at the end; while the user is home a card brings it back.
    pub(super) fn set_mirror(&self, m: Option<MirrorInfo>) {
        if m.is_some() && self.desk.borrow().mirror.is_none() {
            // What was behind the PIN is not under it, nor what its end comes back to.
            self.lock_away("mirroring");
        }
        let page = self.screen.get_page();
        let was = self.desk.borrow().mirror.is_some();
        let back = self.desk.borrow().mirror_back.clone();
        let next = super::super::mirror::page_on_change(was, m.as_ref(), &page, &back);
        match &m {
            Some(i) => {
                log::info!(event = "mirror"; "mirroring {} {}x{}", i.source, i.width, i.height);
                if !was {
                    self.desk.borrow_mut().mirror_back = super::super::mirror::back_page(&page);
                    self.screen.set_face(self.face());
                    self.screen.set_control_open(false);
                    if super::super::webview::visible() {
                        super::super::webview::request_home();
                    }
                    // The user is looking at the phone's picture: bright at once.
                    self.wake(WakeSource::Setup);
                    self.poke_mirror();
                }
                self.screen.set_mirror(true, &i.source, i.width, i.height);
            }
            None => {
                if was {
                    log::info!(event = "mirror"; "mirroring over");
                }
                self.screen.set_mirror(false, "", 0, 0);
                // The last picture goes: the next session starts on its own "waiting" line.
                self.screen.set_mirror_frame(Image::default());
            }
        }
        self.desk.borrow_mut().mirror = m;
        self.show_music();
        if let Some(p) = next {
            self.screen.set_page(&p);
        }
        self.refresh_home();
        self.step();
    }

    /// The music strip: AirPlay music, not the sound of a mirrored screen.
    pub(super) fn show_music(&self) {
        let d = self.desk.borrow();
        self.screen
            .set_music(d.music.as_ref().filter(|_| d.mirror.is_none()));
    }

    /// The mirrored screen is the page on screen (it keeps the backlight up, like "Casa").
    pub(super) fn mirror_shown(&self) -> bool {
        self.desk.borrow().mirror.is_some() && self.screen.get_page() == super::super::mirror::PAGE
    }
}

/// AirPlay's cover art, decoded here and not with `Image::load_from_path`: Slint caches images
/// by path, and every cover is written to the same file. At most 320 px (the page shows 304).
/// What the music page and the home's card show of what plays. AirPlay: the track, "AirPlay ·
/// <sender>"; Music Assistant: the track and the server's name; the radio: the StreamTitle and
/// "Radio · <station>", or the station itself when it sends no title ("Radio" in the screen's
/// language: `radio`).
pub fn music_view(n: &crate::airplay::NowPlaying, untitled: &str, radio: &str) -> MusicView {
    use crate::airplay::MusicSource;
    let (title, source) = match n.kind {
        MusicSource::Radio if n.title.is_empty() => (n.source.clone(), radio.to_string()),
        MusicSource::Radio => (n.title.clone(), format!("{radio} · {}", n.source)),
        MusicSource::AirPlay | MusicSource::Sendspin => (
            if n.title.is_empty() {
                untitled.to_string()
            } else {
                n.title.clone()
            },
            if n.kind == MusicSource::Sendspin {
                n.source.clone()
            } else if n.source.is_empty() {
                "AirPlay".into()
            } else {
                format!("AirPlay · {}", n.source)
            },
        ),
    };
    MusicView {
        title,
        artist: n.artist.clone(),
        album: n.album.clone(),
        source,
        no_next: n.no_next,
        no_previous: n.no_previous,
    }
}

pub(super) fn load_cover(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| log::warn!("cover {}: {e}", path.display()))
        .ok()?;
    let rgba = img.thumbnail(320, 320).to_rgba8();
    let (w, h) = rgba.dimensions();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
    Some(Image::from_rgba8(buf))
}

/// The controls over a mirrored screen that fills the panel stay this long after a touch
/// (as the home button over Home Assistant's view).
pub const MIRROR_CHROME: Duration = Duration::from_secs(4);

/// Mirroring on and no frame for this long: the decoder is stuck, the session is closed.
pub const MIRROR_NO_FRAME: Duration = Duration::from_secs(8);
