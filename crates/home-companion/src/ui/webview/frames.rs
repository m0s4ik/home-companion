// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The page's pictures: imported, shown, given back.

use super::*;

impl<S: Screen> Casa<S> {
    pub(super) fn on_frame(&self, f: proto::Frame, fds: Vec<OwnedFd>) {
        let now = Instant::now();
        if f.has_fds {
            let res = {
                let mut i = self.inner.borrow_mut();
                if i.importer.is_none() {
                    match gl::Importer::new() {
                        Ok(imp) => i.importer = Some(imp),
                        Err(e) => log::warn!("web view: {e}"),
                    }
                }
                match &i.importer {
                    Some(imp) => imp.import(&f, &fds),
                    None => Err("no GL importer".into()),
                }
            };
            match res {
                Ok(t) => {
                    log::info!(
                        "web view: buffer {} imported: {}x{} {} modifier 0x{:x}",
                        f.buffer,
                        f.width,
                        f.height,
                        gl::Importer::fourcc_name(f.fourcc),
                        f.modifier
                    );
                    let old = self.inner.borrow_mut().textures.insert(f.buffer, t);
                    if let Some(old) = old {
                        self.retire(f.buffer, old);
                    }
                }
                Err(e) => {
                    log::warn!("web view: buffer {} import failed: {e}", f.buffer);
                    self.send(Message::Presented(proto::Presented {
                        buffer: f.buffer,
                        skipped: true,
                        seq: f.seq,
                        time_ns: proto::monotonic_ns(),
                    }));
                    self.send(Message::Release { buffer: f.buffer });
                    return;
                }
            }
            drop(fds);
        } else if !self.inner.borrow().textures.contains_key(&f.buffer) {
            log::debug!("web view: frame for unknown buffer {} ignored", f.buffer);
            self.send(Message::Presented(proto::Presented {
                buffer: f.buffer,
                skipped: true,
                seq: f.seq,
                time_ns: proto::monotonic_ns(),
            }));
            return;
        }
        let shown = Shown {
            buffer: f.buffer,
            seq: f.seq,
            received: now,
            answered: false,
            dropped: false,
        };
        let (visible, busy) = {
            let i = self.inner.borrow();
            (i.visible, i.in_flight.is_some() || self.throttled(&i, now))
        };
        if !visible || busy {
            // Not drawn now: hidden (answered at once, kept for `show`), or a frame still
            // waits for its render (the newest one waits, older ones are skipped).
            let shown = if visible {
                shown
            } else {
                self.skip(shown);
                Shown {
                    answered: true,
                    ..shown
                }
            };
            let old = self.inner.borrow_mut().pending.replace(shown);
            if let Some(old) = old {
                self.skip(old);
                if old.buffer != shown.buffer {
                    self.release(old.buffer);
                }
            }
            return;
        }
        self.set_frame(shown);
    }

    /// `presented` (skipped) for a frame that will not be drawn.
    fn skip(&self, f: Shown) {
        if f.answered {
            return;
        }
        self.send(Message::Presented(proto::Presented {
            buffer: f.buffer,
            skipped: true,
            seq: f.seq,
            time_ns: proto::monotonic_ns(),
        }));
    }

    /// `release` once nothing will sample the buffer (not waiting, not being drawn, not on screen).
    pub(super) fn release(&self, buffer: u32) {
        let send = {
            let i = self.inner.borrow();
            let used = i.pending.is_some_and(|p| p.buffer == buffer)
                || i.in_flight.is_some_and(|p| p.buffer == buffer)
                || i.on_screen == Some(buffer)
                || i.image_buffer == Some(buffer);
            !used && i.textures.contains_key(&buffer)
        };
        if send {
            self.send(Message::Release { buffer });
        }
    }

    /// A texture that Slint may be drawing: freed after the next render.
    fn retire(&self, buffer: u32, t: gl::Imported) {
        {
            let mut i = self.inner.borrow_mut();
            if i.image_buffer != Some(buffer) {
                if let Some(imp) = &i.importer {
                    imp.forget(t);
                }
                return;
            }
            i.doomed.push((buffer, t));
        }
        self.queue_tick();
    }

    /// During a conversation over the view, a frame waits until [`CONVERSATION_FRAME`] after the
    /// last one (the housekeeping draws the one kept).
    pub(super) fn throttled(&self, i: &Inner, now: Instant) -> bool {
        matches!(self.ui.phase(), Phase::Listening | Phase::Thinking)
            && now.duration_since(i.frame_set_at) < CONVERSATION_FRAME
    }

    pub(super) fn set_frame(&self, f: Shown) {
        self.inner.borrow_mut().frame_set_at = Instant::now();
        let (img, same) = {
            let i = self.inner.borrow();
            let Some(t) = i.textures.get(&f.buffer) else {
                return;
            };
            (gl::Importer::image(t), i.image_buffer == Some(f.buffer))
        };
        {
            let mut i = self.inner.borrow_mut();
            i.image_buffer = Some(f.buffer);
            i.in_flight = Some(f);
        }
        self.ui.screen.casa_set_frame(img, true);
        if same {
            // The same texture with new content: Slint sees no property change.
            self.ui.screen.window().request_redraw();
        }
        self.queue_tick();
    }

    pub(super) fn clear_frame(&self) {
        {
            let mut i = self.inner.borrow_mut();
            i.image_buffer = None;
            i.in_flight = None;
        }
        self.ui.screen.casa_set_frame(Image::default(), false);
        self.queue_tick();
    }

    /// Runs once the event loop has rendered what was set (the next loop iteration).
    fn queue_tick(&self) {
        if std::mem::replace(&mut self.inner.borrow_mut().tick_queued, true) {
            return;
        }
        let w = self.weak();
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(c) = w.upgrade() {
                c.tick();
            }
        });
    }

    fn tick(&self) {
        self.inner.borrow_mut().tick_queued = false;
        // Textures no frame shows any more.
        {
            let mut i = self.inner.borrow_mut();
            if !i.doomed.is_empty() {
                let keep = if i.visible { i.image_buffer } else { None };
                let doomed = std::mem::take(&mut i.doomed);
                for (b, t) in doomed {
                    if Some(b) == keep {
                        i.doomed.push((b, t));
                    } else if let Some(imp) = &i.importer {
                        imp.forget(t);
                    }
                }
            }
        }
        let Some(f) = self.inner.borrow_mut().in_flight.take() else {
            return;
        };
        self.flipped(f);
        let next = {
            let mut i = self.inner.borrow_mut();
            if i.visible { i.pending.take() } else { None }
        };
        if let Some(n) = next {
            self.set_frame(n);
        }
    }

    fn flipped(&self, f: Shown) {
        let now = Instant::now();
        {
            let mut i = self.inner.borrow_mut();
            if let Some(t) = i.show_at {
                let ms = now.duration_since(t).as_secs_f64() * 1e3;
                if f.answered {
                    log::info!(event = "casa_first_frame", stale = true, ms = ms; "casa: show → stale frame (seq {}) on screen in {ms:.1} ms", f.seq);
                } else {
                    log::info!(event = "casa_first_frame", stale = false, ms = ms; "casa: show → fresh frame (seq {}) on screen in {ms:.1} ms", f.seq);
                    i.show_at = None;
                }
            }
            if !f.answered {
                i.sync.frame(now);
            }
            if !f.answered
                && let Some(t) = i.tap_at.take()
            {
                log::debug!(
                    "casa: touch → frame on screen in {:.1} ms",
                    now.duration_since(t).as_secs_f64() * 1e3
                );
            }
        }
        if !f.answered {
            let (n, lat) = self.stats.get();
            self.stats.set((
                n + 1,
                lat + now.duration_since(f.received).as_micros() as u64,
            ));
            self.send(Message::Presented(proto::Presented {
                buffer: f.buffer,
                skipped: false,
                seq: f.seq,
                time_ns: proto::monotonic_ns(),
            }));
        }
        let old = {
            let mut i = self.inner.borrow_mut();
            i.last_shown = (!f.dropped).then_some(f);
            if f.dropped {
                i.on_screen.take()
            } else {
                i.on_screen.replace(f.buffer).filter(|&o| o != f.buffer)
            }
        };
        if let Some(old) = old {
            self.release(old);
        }
    }

    pub(super) fn on_drop(&self, buffer: u32) {
        let skip = {
            let mut i = self.inner.borrow_mut();
            let p = i.pending.take_if(|p| p.buffer == buffer);
            if i.on_screen == Some(buffer) {
                i.on_screen = None;
            }
            i.last_shown.take_if(|f| f.buffer == buffer);
            if let Some(f) = i.in_flight.as_mut().filter(|f| f.buffer == buffer) {
                f.dropped = true;
            }
            p
        };
        if let Some(p) = skip {
            self.skip(p);
        }
        let t = self.inner.borrow_mut().textures.remove(&buffer);
        if let Some(t) = t {
            self.retire(buffer, t);
        }
        log::debug!("web view: buffer {buffer} dropped");
    }
}
