// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The first start: Home Assistant found on the network, the link by QR, the Wi-Fi, the restart after.

use super::*;

/// The home's pose for the moment, the most lasting first: the link pages, a job under way, one
/// gone well, a reflex's nod; else idle.
/// The pages that set Home Assistant up: the first start's (language, where it is) and the QR
/// link.
pub(super) fn config_page(page: &str) -> bool {
    matches!(page, "welcome" | "find-ha" | "setup")
}

/// Why the link page has no code to show: an https address the body cannot use, or the network.
pub(super) fn cannot_link(hass_url: &str) -> &'static str {
    if hass_url.trim().starts_with("https://") {
        "setup_https"
    } else {
        "setup_cannot"
    }
}

/// The link's QR code as a picture of the page's 264 px square: dark modules on ivory, each
/// module a whole number of pixels (centred; the quiet zone takes the rest), so no module is
/// drawn wider than another.
pub(super) fn qr_image(text: &str) -> Option<Image> {
    const SIZE: usize = 264;
    let (side, modules) = crate::ha::link::qr_modules(text)?;
    let k = (SIZE / side).max(1);
    let size = SIZE.max(side * k);
    let off = (size - side * k) / 2;
    let (dark, light) = ([0x03, 0x05, 0x0d], [0xef, 0xe9, 0xdf]);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % size, i / size);
        let on = x >= off
            && y >= off
            && (x - off) / k < side
            && (y - off) / k < side
            && modules[(y - off) / k * side + (x - off) / k];
        let c = if on { dark } else { light };
        *px = Rgba8Pixel {
            r: c[0],
            g: c[1],
            b: c[2],
            a: 255,
        };
    }
    Some(Image::from_rgba8(buf))
}

impl<S: Screen> Ui<S> {
    /// The pages that find Home Assistant and link to it.
    pub(super) fn wire_link(self: &Rc<Self>) {
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_home_assistant_clicked(move || {
            if ui
                .upgrade()
                .is_some_and(|ui| ui.link_instead_of_home_assistant())
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::HomeAssistant));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_setup_later(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(s) = &ui.settings
            {
                s.save_setup_later();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_search(move || {
            if let Some(ui) = ui.upgrade() {
                ui.start_find();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_pick(move |url| {
            if let Some(ui) = ui.upgrade() {
                ui.pick_home_assistant(&url);
            }
        });
    }

    /// The Wi-Fi bars now and every 15 s (page headers, control center); a fixed 3 in demo mode.
    pub fn start_wifi(&self) {
        if self.opts.demo.is_some() {
            self.screen.set_wifi_level(3);
            return;
        }
        let ui = self.this.borrow().clone();
        let read = move || {
            if let Some(ui) = ui.upgrade() {
                ui.screen.set_wifi_level(wifi_level("wlan0").unwrap_or(-1));
            }
        };
        read();
        self.wifi_timer
            .start(TimerMode::Repeated, Duration::from_secs(15), read);
    }

    /// The setup page opened: listen for Home Assistant's answer and show the QR code.
    pub(super) fn start_link(&self) {
        if self.link.borrow().is_some() || self.opts.demo.is_some() {
            return;
        }
        *self.wifi_name.borrow_mut() = wifi_ssid("wlan0");
        self.refresh_desk();
        let name = self.character.name.clone();
        let (setup, no_url) = {
            let l = self.locale.borrow();
            let setup = self.opts.link.clone().map(|mut s| {
                s.name = name.clone();
                s.done_text = word(&l, "link_page_done", &name);
                s.failed_text = word(&l, "link_page_failed", &name);
                s
            });
            (setup, word(&l, "setup_no_url", &name))
        };
        let linked = self.ha_linked.get();
        let Some(setup) = setup else {
            self.screen.set_setup_link(None, &no_url, false);
            return;
        };
        let cannot = cannot_link(&setup.hass_url);
        match crate::ha::link::Link::start(setup) {
            Ok(link) => {
                let qr = qr_image(&link.authorize_url);
                let status = if linked {
                    word(&self.locale.borrow(), "setup_already", &name)
                } else {
                    String::new()
                };
                self.screen.set_setup_link(qr, &status, false);
                *self.link.borrow_mut() = Some(link);
            }
            Err(e) => {
                log::warn!(event = "ha_link"; "Home Assistant link: {e}");
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, cannot, &name), false);
            }
        }
    }

    /// The page the first start opens with, if any (the device only): the language never
    /// chosen, then Home Assistant never found (until "Più tardi"), then the QR link (until
    /// "Più tardi" or linked).
    pub(super) fn first_page(&self) -> Option<&'static str> {
        if !self.opts.setup_at_start || self.room_locked() {
            return None;
        }
        if self.language_pending.get() {
            return Some("welcome");
        }
        let later = self.settings.as_ref().is_some_and(Settings::setup_later);
        if later || self.ha_linked.get() {
            return None;
        }
        Some(if self.opts.first_start.home_assistant {
            "find-ha"
        } else {
            "setup"
        })
    }

    /// The start-up animation stops at once (a first-start page needs the desk now).
    pub(super) fn end_loading(&self) {
        {
            let mut m = self.motion.borrow_mut();
            if m.loading_until.take().is_none() {
                return;
            }
            Self::drop_loading_clip(&mut m);
        }
        self.wake(WakeSource::Start);
        self.show(self.phase.get());
    }

    /// The welcome page's languages: every locale file, each named in itself, and "Welcome"
    /// in each of them.
    pub(super) fn set_welcome(&self) {
        let rows: Vec<(String, String, String)> = locale::available(&self.opts.locales)
            .into_iter()
            .filter_map(|code| {
                let l = locale::load(&self.opts.locales, &code)
                    .map_err(|e| log::warn!("locale {code}: {}", e.join("; ")))
                    .ok()?;
                Some((code, l.name.clone(), l.text("first_welcome").to_string()))
            })
            .collect();
        let title = welcome_title(rows.iter().map(|r| r.2.as_str()));
        let rows: Vec<(String, String)> = rows.into_iter().map(|(c, n, _)| (c, n)).collect();
        self.screen.set_welcome(&title, &rows);
    }

    /// Looks for Home Assistant on the network (its own thread; [`Ui::poll_find`] shows it).
    pub(super) fn start_find(&self) {
        if self.opts.demo.is_some() {
            log::info!("demo: Search again");
            return;
        }
        if self.find.borrow().is_some() {
            return;
        }
        self.screen.set_find("searching", &[], "");
        *self.find.borrow_mut() = Some(crate::ha::discover::spawn());
    }

    pub(super) fn poll_find(&self) {
        let outcome = match self.find.borrow().as_ref().map(Receiver::try_recv) {
            Some(Ok(o)) => o,
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) | None => return,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                crate::ha::discover::Outcome::Failed("no answer".into())
            }
        };
        self.find.borrow_mut().take();
        let l = self.locale.borrow();
        let (state, rows, line) = find_view(&outcome, &|k| word(&l, k, &self.character.name));
        drop(l);
        self.screen.set_find(state, &rows, &line);
        self.wake(WakeSource::Setup);
    }

    /// One Home Assistant picked: saved in the settings, a moment of "saving", then the body
    /// starts again with it (main.rs) and the QR link page follows.
    pub(super) fn pick_home_assistant(&self, url: &str) {
        log::info!(event = "ha_picked", url = url; "first start: Home Assistant {url} picked");
        let Some(s) = &self.settings else {
            log::info!("demo: nothing saved");
            return;
        };
        if let Err(e) = s.save_ha_url(url) {
            log::warn!("{}: {e}", s.path.display());
            let line = self
                .locale
                .borrow()
                .text("find_failed")
                .replace("{error}", &e.to_string());
            self.screen.set_find("none", &[], &line);
            return;
        }
        s.clear_setup_later();
        self.screen.set_find("saving", &[], "");
        self.restart_soon(Why::HomeAssistant, RESTART_IN);
    }

    /// The body starts again `left` from now: the notice says so, over everything, until then.
    pub(super) fn restart_soon(&self, why: Why, left: Duration) {
        log::info!(event = "restart_notice", left_ms = left.as_millis() as u64; "restarting soon: {why:?}");
        self.wake(WakeSource::Setup);
        self.show_restart(&why);
        let now = Instant::now();
        *self.restart.borrow_mut() = Some(Countdown::new(why, now, left));
        self.tick_restart(now);
    }

    pub(super) fn show_restart(&self, why: &Why) {
        let l = self.locale.borrow();
        let w = |k: &str| word(&l, k, &self.character.name);
        let (key, what) = why.words();
        self.screen.set_restart(Some(&RestartView {
            title: w("restart_title"),
            text: w(key).replace("{what}", what),
            note: w("restart_note"),
        }));
    }

    /// The countdown on the screen; true once it is over and the restart is the body's own.
    pub(super) fn tick_restart(&self, now: Instant) -> bool {
        let r = self.restart.borrow();
        let Some(n) = r.as_ref() else { return false };
        let (seconds, left) = n.left(now);
        self.screen.set_restart_left(seconds, left);
        if n.why.ours() {
            return n.over(now);
        }
        if n.late(now) {
            drop(r);
            self.restart_off();
        }
        false
    }

    pub(super) fn restart_off(&self) {
        *self.restart.borrow_mut() = None;
        self.screen.set_restart(None);
    }

    /// The link's news (from [`Ui::poll`]).
    pub(super) fn poll_link(&self) {
        // The QR code is being scanned with the phone: no touch for a while, but the user is
        // looking at it. Kept bright (every few seconds, not every poll).
        if self.link.borrow().is_some()
            && self
                .ha_keep
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.ha_keep.set(Some(Instant::now()));
            self.wake(WakeSource::Setup);
        }
        // "Linked" stays on screen a moment, then "opening Home Assistant…" until its view is
        // ready and slides in over this page (webview.rs).
        if self
            .link_done
            .get()
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(1500))
        {
            self.link_done.set(None);
            if self.screen.get_page() == "setup"
                && self.ha_setup.borrow().is_some()
                && !self.ha_configured()
            {
                // First link: Home Assistant is set up for the body, with the user's yes.
                self.ha_page.borrow_mut().after_link = true;
                self.screen.set_page("ha");
            } else if self.screen.get_page() == "setup" && super::super::webview::present() {
                let l = self.locale.borrow();
                self.screen.set_setup_link(
                    None,
                    &word(&l, "setup_opening", &self.character.name),
                    true,
                );
                drop(l);
                self.pass_view();
                super::super::webview::request_open();
            }
        }
        let ev = match self.link.borrow().as_ref() {
            Some(l) => l.poll(),
            None => return,
        };
        let name = self.character.name.clone();
        match ev {
            Some(crate::ha::link::LinkEvent::Linked) => {
                self.link.borrow_mut().take();
                self.wake(WakeSource::Setup);
                self.ha_linked.set(true);
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, "setup_linked", &name), true);
                drop(l);
                self.refresh_settings();
                super::super::webview::request_login();
                self.link_done.set(Some(Instant::now()));
                self.send(UiEvent::Success);
            }
            Some(crate::ha::link::LinkEvent::Failed(_)) => {
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, "setup_failed", &name), false);
            }
            None => {}
        }
    }
}

/// The control center's brightness by hand: `percent` of the configured full level when
/// awake, the home's dim level in the same proportion.
pub(super) fn manual_levels(full: Levels, percent: u8) -> Levels {
    let active = (full.active as u64 * percent.clamp(1, 100) as u64 / 100).max(20) as u32;
    let idle = (active as u64 * full.idle as u64 / full.active.max(1) as u64).max(10) as u32;
    Levels { idle, active }
}

/// The Wi-Fi signal as bars (`iw dev <if> link`, no privilege needed): 0 not connected, else
/// 1..4 from the signal in dBm; None without `iw`.
fn wifi_level(interface: &str) -> Option<i32> {
    let out = std::process::Command::new("/usr/sbin/iw")
        .args(["dev", interface, "link"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    Some(parse_wifi_level(&String::from_utf8_lossy(&out.stdout)))
}

/// Bars from `iw dev <if> link`: "Not connected." → 0; "signal: -61 dBm" → 3.
pub fn parse_wifi_level(text: &str) -> i32 {
    let dbm = text.lines().find_map(|l| {
        l.trim()
            .strip_prefix("signal:")
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse::<i32>().ok())
    });
    match dbm {
        None => 0,
        Some(d) if d >= -55 => 4,
        Some(d) if d >= -65 => 3,
        Some(d) if d >= -75 => 2,
        Some(_) => 1,
    }
}

/// The network a Wi-Fi interface is on (`iw dev <if> info`: nl80211 GET_INTERFACE, no privilege
/// needed); None without `iw` or a network.
pub(super) fn wifi_ssid(interface: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/iw")
        .args(["dev", interface, "info"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_ssid(&String::from_utf8_lossy(&out.stdout))
}

/// The `ssid` line of `iw dev <if> info`.
/// "Welcome · Benvenuto": each language's word once, in the locales' order.
pub fn welcome_title<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for w in words.filter(|w| !w.is_empty()) {
        if !seen.contains(&w) {
            seen.push(w);
        }
    }
    seen.join(" · ")
}

/// The first start's Home Assistant page for a search's outcome: its state, the rows (name,
/// URL) and the line of explanation (`word` gives the locale's words with `{name}` filled in).
pub fn find_view(
    o: &crate::ha::discover::Outcome,
    word: &dyn Fn(&str) -> String,
) -> (&'static str, Vec<(String, String)>, String) {
    use crate::ha::discover::Outcome;
    match o {
        Outcome::Found(f) if !f.is_empty() => (
            "found",
            f.iter().map(|f| (f.name.clone(), f.url.clone())).collect(),
            // Shown, but not to be picked (`set_find`): why.
            if f.iter().any(|f| f.url.starts_with("https://")) {
                word("setup_https")
            } else {
                String::new()
            },
        ),
        Outcome::Found(_) => ("none", Vec::new(), word("find_none_text")),
        Outcome::NotInstalled => ("none", Vec::new(), word("find_missing")),
        Outcome::Failed(e) => (
            "none",
            Vec::new(),
            word("find_failed").replace("{error}", e),
        ),
    }
}

fn parse_ssid(info: &str) -> Option<String> {
    info.lines()
        .find_map(|l| l.trim().strip_prefix("ssid "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
