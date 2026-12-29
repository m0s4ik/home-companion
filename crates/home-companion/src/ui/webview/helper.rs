// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The helper process: connected, spoken to, gone.

use super::*;

impl<S: Screen> Casa<S> {
    pub(super) fn drain(&self) {
        loop {
            let next = self.queue.lock().unwrap().pop_front();
            let Some((generation, ev)) = next else { break };
            match ev {
                link::Event::Connected { sock, hello, pid } => {
                    self.connected(generation, sock, hello, pid)
                }
                link::Event::Message(m, fds) => {
                    if self.current_generation() == Some(generation) {
                        self.on_message(m, fds);
                    }
                }
                link::Event::Disconnected(why) => {
                    if self.current_generation() == Some(generation) {
                        self.disconnect(&why);
                    }
                }
            }
        }
    }

    fn current_generation(&self) -> Option<u64> {
        self.inner.borrow().conn.as_ref().map(|c| c.generation)
    }

    pub(super) fn connected(
        &self,
        generation: u64,
        sock: Arc<OwnedFd>,
        hello: proto::Hello,
        pid: Option<i32>,
    ) {
        if self.inner.borrow().conn.is_some() {
            self.disconnect("replaced by a new connection");
        }
        let freezer = match pid.map(system::freeze_file) {
            Some(Ok(f)) => system::Freezer::new(f),
            Some(Err(why)) => {
                let mut i = self.inner.borrow_mut();
                if !i.freeze_note {
                    i.freeze_note = true;
                    log::info!("web view: {why}");
                }
                system::Freezer::none()
            }
            None => system::Freezer::none(),
        };
        if hello.width != 1280 || hello.height != 800 {
            log::warn!(
                "web view: the helper renders {}x{}: drawn scaled to the screen",
                hello.width,
                hello.height
            );
        }
        let visible = {
            let mut i = self.inner.borrow_mut();
            i.conn = Some(Conn {
                sock,
                generation,
                out: VecDeque::new(),
                stuck_since: None,
                freezer,
                pausable: hello.version >= 2,
                paused: false,
            });
            i.page_loaded = self.cfg.preload;
            i.warming = (self.cfg.preload && !i.visible).then(Instant::now);
            // A new helper has been hidden for no time: the old one's hidden time would freeze it
            // before it loads anything.
            i.hidden_since = Instant::now();
            i.status = Status::Ok;
            i.message.clear();
            i.visible
        };
        self.show_status();
        self.send(Message::Guard {
            paths: self.cfg.heavy_views.clone(),
        });
        let warming = self.inner.borrow().warming.is_some();
        if warming {
            log::info!(event = "casa_warm"; "casa: preloading the dashboard (drawn, not shown)");
        }
        self.send(if visible || warming {
            Message::Show
        } else {
            Message::Hide
        });
        if visible {
            self.inner.borrow_mut().show_at = Some(Instant::now());
            self.load_page();
        }
    }

    /// The connection is gone: every texture goes (after the next render: Slint may still draw
    /// the one on screen), the card says so; link.rs reconnects.
    pub(super) fn disconnect(&self, why: &str) {
        let Some(conn) = self.inner.borrow_mut().conn.take() else {
            return;
        };
        // SAFETY: shutdown on our own socket: the link thread's reads end (EOF).
        unsafe { libc::shutdown(conn.sock.as_raw_fd(), libc::SHUT_RDWR) };
        drop(conn); // thaws a frozen helper
        log::warn!(event = "casa_disconnected", reason = why; "web view: helper disconnected: {why}");
        {
            let mut i = self.inner.borrow_mut();
            let all: Vec<u32> = i.textures.keys().copied().collect();
            for id in all {
                if let Some(t) = i.textures.remove(&id) {
                    i.doomed.push((id, t));
                }
            }
            i.pending = None;
            i.in_flight = None;
            i.on_screen = None;
            i.last_shown = None;
            i.status = Status::Offline;
            i.menu = None;
            i.confirm = None;
        }
        self.ui.screen.casa_set_menu(None);
        self.ui.screen.casa_set_confirm(None);
        self.clear_frame();
        self.show_status();
    }

    pub(super) fn send(&self, m: Message) {
        let mut i = self.inner.borrow_mut();
        let Some(c) = i.conn.as_mut() else { return };
        if !c.out.is_empty() {
            queue(&mut c.out, m);
            let n = c.out.len();
            drop(i);
            if n > 512 {
                self.disconnect("the helper does not read (512 messages waiting)");
            }
            return;
        }
        match proto::send(c.sock.as_fd(), &m, &[]) {
            Ok(()) => {}
            Err(proto::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                c.out.push_back(m);
                c.stuck_since.get_or_insert_with(Instant::now);
            }
            Err(e) => {
                drop(i);
                self.disconnect(&format!("send: {e}"));
            }
        }
    }

    /// Sends what waits; a helper that has not read anything for 3 s is hung: dropped.
    pub(super) fn flush(&self) {
        let mut hung = None;
        {
            let mut i = self.inner.borrow_mut();
            let Some(c) = i.conn.as_mut() else { return };
            while let Some(m) = c.out.front() {
                match proto::send(c.sock.as_fd(), m, &[]) {
                    Ok(()) => {
                        c.out.pop_front();
                        c.stuck_since = None;
                    }
                    Err(proto::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        hung = Some(format!("send: {e}"));
                        break;
                    }
                }
            }
            if c.out.is_empty() {
                c.stuck_since = None;
            } else if c.freezer.frozen() {
                // We froze it: it cannot read, it is not hung. (A paused helper still reads.)
                c.stuck_since = Some(Instant::now());
            } else if c
                .stuck_since
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(3))
            {
                hung = Some(format!(
                    "the helper has not read for 3 s ({} messages waiting): hung?",
                    c.out.len()
                ));
            }
        }
        if let Some(why) = hung {
            self.disconnect(&why);
        }
    }

    fn on_message(&self, m: Message, fds: Vec<OwnedFd>) {
        match m {
            Message::Frame(f) => self.on_frame(f, fds),
            Message::Drop { buffer } => self.on_drop(buffer),
            Message::State(s) => {
                // The dashboard is there: its endless animations off the screen stop drawing.
                if s.state == LoadState::Ready && self.inner.borrow().page_loaded {
                    self.send(Message::Load {
                        url: javascript_url(OFFSCREEN_JS),
                    });
                    self.end_warm("ready");
                }
                // The idle page (no dashboard yet): its states mean nothing (its readiness check
                // runs out after 90 s).
                if !self.inner.borrow().page_loaded {
                    log::debug!("web view: idle page state {:?}", s.state);
                    return;
                }
                {
                    let mut i = self.inner.borrow_mut();
                    match s.state {
                        LoadState::Loading => {
                            i.status = Status::Loading;
                            i.progress = s.progress_milli as f32 / 1000.0;
                        }
                        LoadState::Ready => {
                            i.status = Status::Ok;
                            i.progress = 1.0;
                        }
                        LoadState::Error => {
                            i.status = Status::Error;
                            // The helper's text is English and technical: logged, not shown.
                            log::warn!(event = "casa_error"; "web view: {}", s.message);
                            i.message = if s.message.contains("did not show its content") {
                                i.labels.page_timeout.clone()
                            } else {
                                i.labels.page_error.clone()
                            };
                        }
                    }
                }
                log::debug!(
                    "web view: state {:?} {} {:?} {:?}",
                    s.state,
                    s.progress_milli,
                    s.title,
                    s.message
                );
                self.show_status();
            }
            Message::Menu(m) => {
                let visible = self.inner.borrow().visible;
                if !visible {
                    self.send(Message::MenuResult {
                        menu: m.menu,
                        index: -1,
                    });
                    return;
                }
                let rows: Vec<MenuRow> = m
                    .items
                    .iter()
                    .enumerate()
                    .map(|(n, it)| {
                        (
                            it.label.clone(),
                            it.flags & proto::MENU_ITEM_ENABLED != 0,
                            it.flags & proto::MENU_ITEM_GROUP != 0,
                            n as i32 == m.selected,
                        )
                    })
                    .collect();
                log::info!("casa: menu {} with {} items", m.menu, rows.len());
                if let Some(old) = self.inner.borrow_mut().menu.replace(m.menu) {
                    log::debug!("casa: menu {old} replaced");
                }
                self.ui.screen.casa_set_menu(Some(&rows));
            }
            Message::Confirm(c) => {
                let (visible, text) = {
                    let i = self.inner.borrow();
                    (i.visible, i.labels.heavy.clone())
                };
                if !visible {
                    self.send(Message::ConfirmResult {
                        id: c.id,
                        accepted: false,
                    });
                    return;
                }
                if self.inner.borrow().heavy_opened.contains(&c.path) {
                    // Opened before: no question, a short note instead.
                    log::info!("casa: heavy view {}: opened before, no question", c.path);
                    self.send(Message::ConfirmResult {
                        id: c.id,
                        accepted: true,
                    });
                    let note = {
                        let mut i = self.inner.borrow_mut();
                        i.note_until = Some(Instant::now() + Duration::from_secs(2));
                        i.labels.heavy_note.clone()
                    };
                    self.ui.screen.casa_set_note(&note);
                    return;
                }
                log::info!("casa: heavy view {}: asking", c.path);
                {
                    let mut i = self.inner.borrow_mut();
                    i.confirm = Some(c.id);
                    i.confirm_path = Some(c.path.clone());
                }
                self.ui.screen.casa_set_confirm(Some(&text));
            }
            Message::Hello(_) => {}
            other => log::debug!("web view: unexpected from the helper: {:?}", other.kind()),
        }
    }
}

/// Queues a message for a helper that is behind: a touch motion replaces the previous one.
pub(super) fn queue(out: &mut VecDeque<Message>, m: Message) {
    if let Message::Touch(t) = &m
        && t.kind == WebTouch::Motion
        && let Some(Message::Touch(last)) = out.back_mut()
        && last.kind == WebTouch::Motion
        && last.id == t.id
    {
        *last = *t;
        return;
    }
    out.push_back(m);
}
