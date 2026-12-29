// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the view needs of the screen: its words, its menu, its signs.

use super::*;

/// The words of "Casa" in the user's language.
#[derive(Debug, Clone, Default)]
pub struct Labels {
    pub home: String,
    pub retry: String,
    pub loading: String,
    pub offline: String,
    pub open: String,
    pub cancel: String,
    pub release: String,
    pub heavy: String,
    pub heavy_title: String,
    pub heavy_note: String,
    pub close: String,
    pub offline_text: String,
    pub no_gpu: String,
    /// The helper's own error texts are English: shown with these words instead.
    pub page_error: String,
    pub page_timeout: String,
}

impl Labels {
    /// The locale's words (`{name}` = the character's); English for the ones it lacks (an
    /// older locales directory).
    pub(super) fn of(t: &locale::Locale, name: &str) -> Labels {
        let w = |k: &str, en: &str| -> String {
            match t.text(k) {
                v if v == k => en.replace("{name}", name),
                v => v.replace("{name}", name),
            }
        };
        Labels {
            home: w("casa_home", "Home"),
            retry: w("casa_retry", "Retry"),
            page_error: w("casa_page_error", "Home Assistant's page did not open."),
            page_timeout: w(
                "casa_page_timeout",
                "Home Assistant's page did not finish loading.",
            ),
            loading: w("casa_loading", "Loading Home Assistant…"),
            offline: w(
                "casa_offline",
                "Home Assistant's view is not available right now.",
            ),
            open: w("casa_open", "Open it"),
            cancel: w("casa_cancel", "Cancel"),
            release: w("casa_release", "Release to go back to {name}"),
            heavy: w(
                "casa_heavy",
                "It takes about 10 seconds to open and uses a lot of memory.",
            ),
            heavy_title: w("casa_heavy_title", "This view is heavy"),
            heavy_note: w("casa_heavy_note", "Heavy view: it takes a while"),
            close: w("close", "Close"),
            offline_text: w(
                "ha_unavailable_text",
                "Home Assistant is not answering. I retry by myself every 30 seconds; timers and alarms keep working.",
            ),
            no_gpu: w(
                "casa_no_gpu",
                "Home Assistant's view needs the GPU renderer.",
            ),
        }
    }
}

/// One row of a native option menu: (label, enabled, group label, selected).
pub type MenuRow = (String, bool, bool, bool);

/// The parts of the generated window that "Casa" uses (`CasaBridge`, ui/pages/casa.slint).
pub trait CasaScreen {
    fn casa_set_visible(&self, v: bool);
    fn casa_set_frame(&self, i: Image, has: bool);
    fn casa_set_status(&self, status: &str, progress: f32, message: &str);
    fn casa_set_labels(&self, l: &Labels, offline: &str);
    fn casa_set_menu(&self, rows: Option<&[MenuRow]>);
    fn casa_set_confirm(&self, text: Option<&str>);
    fn casa_set_pull(&self, pull: f32, armed: bool);
    /// The page's way in and out: pushed `px` away along its swipe, animated or at once.
    fn casa_set_slide(&self, px: f32, animated: bool);
    /// The swipe up from the bottom edge is on (its indicator bar is shown).
    fn casa_set_edge_swipe(&self, on: bool);
    /// The edge of the home button, the indicator bar and the swipe ("bottom", "left"…).
    fn casa_set_edge(&self, edge: &str);
    /// A short line under the toolbar ("" = none).
    fn casa_set_note(&self, note: &str);
    /// The character's face (the swipe chip, the conversation bar).
    fn casa_set_face(&self, face: Image);
    /// The home button and the indicator bar are shown.
    fn casa_set_controls(&self, shown: bool);
    /// The home button: top left (logical pixels), a finger on it, being dragged.
    fn casa_set_home_button(&self, x: f32, y: f32, pressed: bool, dragging: bool);
    /// The sign on the home button ([`sync::Sign::name`]), the time of the last data ("09:12")
    /// and the turn of what turns (degrees).
    fn casa_set_sync(&self, sign: &str, time: &str, turn: f32);
    fn casa_on_home(&self, f: impl Fn() + 'static);
    fn casa_on_retry(&self, f: impl Fn() + 'static);
    fn casa_on_menu_chosen(&self, f: impl Fn(i32) + 'static);
    fn casa_on_confirm(&self, f: impl Fn(bool) + 'static);
}

macro_rules! impl_casa {
    ($m:ident) => {
        impl CasaScreen for super::super::$m::CompanionWindow {
            fn casa_set_visible(&self, v: bool) {
                self.global::<super::super::$m::CasaBridge>().set_visible(v)
            }
            fn casa_set_frame(&self, i: Image, has: bool) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_frame(i);
                b.set_has_frame(has);
            }
            fn casa_set_status(&self, status: &str, progress: f32, message: &str) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_status(status.into());
                b.set_progress(progress);
                b.set_message(message.into());
            }
            fn casa_set_labels(&self, l: &Labels, offline: &str) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_label_home(l.home.as_str().into());
                b.set_label_retry(l.retry.as_str().into());
                b.set_label_loading(l.loading.as_str().into());
                b.set_label_offline(offline.into());
                b.set_label_open(l.open.as_str().into());
                b.set_label_cancel(l.cancel.as_str().into());
                b.set_label_release(l.release.as_str().into());
                b.set_label_heavy_title(l.heavy_title.as_str().into());
                b.set_label_close(l.close.as_str().into());
                b.set_label_offline_text(l.offline_text.as_str().into());
            }
            fn casa_set_menu(&self, rows: Option<&[MenuRow]>) {
                let b = self.global::<super::super::$m::CasaBridge>();
                match rows {
                    Some(rows) => {
                        let v: Vec<super::super::$m::CasaMenuRow> = rows
                            .iter()
                            .map(|(l, e, g, s)| super::super::$m::CasaMenuRow {
                                label: l.as_str().into(),
                                enabled: *e,
                                group: *g,
                                selected: *s,
                            })
                            .collect();
                        b.set_menu_items(ModelRc::new(VecModel::from(v)));
                        b.set_menu_open(true);
                    }
                    None => b.set_menu_open(false),
                }
            }
            fn casa_set_confirm(&self, text: Option<&str>) {
                let b = self.global::<super::super::$m::CasaBridge>();
                if let Some(t) = text {
                    b.set_confirm_text(t.into());
                }
                b.set_confirm_open(text.is_some());
            }
            fn casa_set_slide(&self, px: f32, animated: bool) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_slide_animated(animated);
                b.set_slide(px);
            }
            fn casa_set_pull(&self, pull: f32, armed: bool) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_pull(pull);
                b.set_pull_armed(armed);
            }
            fn casa_set_edge_swipe(&self, on: bool) {
                self.global::<super::super::$m::CasaBridge>()
                    .set_edge_swipe(on)
            }
            fn casa_set_edge(&self, edge: &str) {
                self.global::<super::super::$m::CasaBridge>()
                    .set_edge(edge.into())
            }
            fn casa_set_note(&self, note: &str) {
                self.global::<super::super::$m::CasaBridge>()
                    .set_note(note.into())
            }
            fn casa_set_face(&self, face: Image) {
                self.global::<super::super::$m::CasaBridge>().set_face(face)
            }
            fn casa_set_controls(&self, shown: bool) {
                self.global::<super::super::$m::CasaBridge>()
                    .set_controls_shown(shown)
            }
            fn casa_set_home_button(&self, x: f32, y: f32, pressed: bool, dragging: bool) {
                let b = self.global::<super::super::$m::CasaBridge>();
                // Dragging first: the snap back to an edge animates, the drag does not.
                b.set_home_dragging(dragging);
                b.set_home_pressed(pressed);
                b.set_home_x(x);
                b.set_home_y(y);
            }
            fn casa_set_sync(&self, sign: &str, time: &str, turn: f32) {
                let b = self.global::<super::super::$m::CasaBridge>();
                b.set_sync(sign.into());
                b.set_sync_time(time.into());
                b.set_sync_turn(turn);
            }
            fn casa_on_home(&self, f: impl Fn() + 'static) {
                self.global::<super::super::$m::CasaBridge>().on_home(f)
            }
            fn casa_on_retry(&self, f: impl Fn() + 'static) {
                self.global::<super::super::$m::CasaBridge>().on_retry(f)
            }
            fn casa_on_menu_chosen(&self, f: impl Fn(i32) + 'static) {
                self.global::<super::super::$m::CasaBridge>()
                    .on_menu_chosen(f)
            }
            fn casa_on_confirm(&self, f: impl Fn(bool) + 'static) {
                self.global::<super::super::$m::CasaBridge>()
                    .on_confirm_answered(f)
            }
        }
    };
}

impl_casa!(sw);
