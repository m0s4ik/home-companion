// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The fingers on the view: to the page, or to the home button.

use super::*;

impl<S: Screen> Casa<S> {
    pub(super) fn send_touch(&self, kind: WebTouch, x: f32, y: f32) {
        self.send(Message::Touch(proto::Touch {
            kind,
            id: 0,
            x,
            y,
            time_ns: proto::monotonic_ns(),
        }));
    }

    /// A touch of the screen while "Casa" may be visible: true = taken (not for Slint).
    pub fn touch(&self, ev: &TouchEvent) -> bool {
        let (x, y) = (ev.x, ev.y);
        let target = {
            let mut i = self.inner.borrow_mut();
            if !i.visible {
                return false;
            }
            let now = Instant::now();
            if ev.kind == TouchKind::Down {
                // The button takes the touch only if it was shown already (and not under a
                // menu or the warning): a touch on its spot while hidden is the page's.
                // Shown for a sign (sync.rs) it takes a tap too: else it goes to the page under it.
                let on_home = (i.controls.armed(now) || i.sync_shown.0 != sync::Sign::None)
                    && i.menu.is_none()
                    && i.confirm.is_none()
                    && i.place.hit(x, y);
                let talking = matches!(
                    self.ui.phase(),
                    Phase::Listening | Phase::Thinking | Phase::Speaking | Phase::Error
                );
                let on_bar = talking && x >= BAR.0 && x < BAR.2 && y >= BAR.1 && y < BAR.3;
                let overlay = i.menu.is_some()
                    || self.ui.screen.get_control_open()
                    || self.ui.house_overlay(x, y)
                    || i.confirm.is_some()
                    || on_bar
                    || matches!(i.status, Status::Error | Status::Offline)
                    || i.image_buffer.is_none();
                i.target = if on_home {
                    i.drag = Some(controls::Drag::start(i.place, (x, y)));
                    Target::Button
                } else if overlay {
                    Target::Slint
                } else {
                    Target::Page
                };
                i.last_touch = now;
                i.tap_at = Some(now);
            }
            // Any touch brings the controls up, and keeps them up.
            i.controls.poke(now);
            let t = i.target;
            if ev.kind == TouchKind::Up {
                i.target = Target::None;
            }
            t
        };
        self.update_controls(Instant::now());
        match target {
            Target::Slint => false,
            Target::None => true,
            Target::Button => {
                self.button_touch(ev);
                true
            }
            Target::Page => {
                let kind = match ev.kind {
                    TouchKind::Down => gesture::Kind::Down,
                    TouchKind::Move => gesture::Kind::Move,
                    TouchKind::Up => gesture::Kind::Up,
                };
                let (route, pull, armed, top) = {
                    let mut i = self.inner.borrow_mut();
                    if kind == gesture::Kind::Down {
                        i.top_touch = i.swipe.side() != controls::Edge::Top && y < i.top.edge;
                    }
                    if i.top_touch {
                        let r = i.top.event(kind, x, y);
                        (r, 0.0, false, true)
                    } else {
                        let r = i.swipe.event(kind, x, y);
                        // Every touch that started near the swipe's edge, said once it is over:
                        // where it started and how far it went (Andrea, 2026-11-15: the swipe
                        // works one time out of two).
                        if let Some(t) = i.swipe.finished()
                            && t.down_in < 120.0
                        {
                            log::info!(
                                event = "edge_swipe", outcome = t.outcome, down_in = t.down_in as f64,
                                max_in = t.max_in as f64, up_in = t.up_in as f64, edge = i.swipe.side().name();
                                "casa: touch from the {} edge: {} (started {:.0} px in, reached {:.0}, let go at {:.0})",
                                i.swipe.side().name(), t.outcome, t.down_in, t.max_in, t.up_in
                            );
                        }
                        (r, i.swipe.pull(), i.swipe.armed(), false)
                    }
                };
                if !top {
                    self.ui.screen.casa_set_pull(pull, armed);
                }
                let wk = match ev.kind {
                    TouchKind::Down => WebTouch::Down,
                    TouchKind::Move => WebTouch::Motion,
                    TouchKind::Up => WebTouch::Up,
                };
                match route {
                    gesture::Route::Page => self.send_touch(wk, x, y),
                    gesture::Route::Hold => {}
                    gesture::Route::PageFrom { x: x0, y: y0 } => {
                        self.send_touch(WebTouch::Down, x0, y0);
                        self.send_touch(wk, x, y);
                    }
                    gesture::Route::Tap { x: x0, y: y0 } => {
                        self.send_touch(WebTouch::Down, x0, y0);
                        self.send_touch(WebTouch::Up, x0, y0);
                    }
                    gesture::Route::Home if top => {
                        log::info!(event = "control_center", from = "casa"; "control center over Home Assistant");
                        self.ui.open_control();
                    }
                    gesture::Route::Home => {
                        self.ui.home_sound();
                        self.close("swipe in from the edge")
                    }
                }
                true
            }
        }
    }

    /// A touch that started on the home button: a tap goes home, a drag moves it.
    fn button_touch(&self, ev: &TouchEvent) {
        let mut i = self.inner.borrow_mut();
        let Some(mut d) = i.drag else { return };
        match ev.kind {
            TouchKind::Down => {
                drop(i);
                self.show_button(None);
            }
            TouchKind::Move => {
                let at = d.motion(ev.x, ev.y);
                i.drag = Some(d);
                drop(i);
                if at.is_some() {
                    self.show_button(at);
                }
            }
            TouchKind::Up => {
                i.drag = None;
                match d.end(ev.x, ev.y) {
                    controls::DragEnd::Tap => {
                        drop(i);
                        self.show_button(None);
                        self.ui.home_sound();
                        self.close("home button");
                    }
                    controls::DragEnd::Moved(p) => {
                        i.place = p;
                        drop(i);
                        self.show_button(None);
                        log::info!(
                            event = "casa_home_button", edge = p.edge.name(), offset = p.offset as f64;
                            "casa: home button moved to the {} edge at {:.0}", p.edge.name(), p.offset
                        );
                        crate::settings::Settings::in_dir(&self.state_dir)
                            .save_casa_home_button(p.edge.name(), p.offset);
                    }
                }
            }
        }
    }

    /// The home button where it rests, or at `dragged` (top left) under the finger.
    pub(super) fn show_button(&self, dragged: Option<(f32, f32)>) {
        let (place, drag) = {
            let mut i = self.inner.borrow_mut();
            // The indicator bar and the swipe follow the button to its edge.
            if i.drag.is_none() {
                let edge = i.place.edge;
                i.swipe.set_side(edge);
            }
            (i.place, i.drag)
        };
        if drag.is_none() {
            self.ui.screen.casa_set_edge(place.edge.name());
        }
        let pressed = drag.is_some();
        let moving = drag.is_some_and(|d| d.moving());
        let (x, y) = match dragged {
            Some(xy) if moving => xy,
            _ if moving => return,
            _ => place.xy(),
        };
        self.ui.screen.casa_set_home_button(x, y, pressed, moving);
    }
}
