// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`] for the window Slint generates: plain data in, rows and models out.

pub(crate) mod state;

use super::*;

/// The board's tiles in Slint's struct.
fn board_tiles<T: From<BoardTileFields>>(tiles: &[board::draw::TileDraw]) -> Vec<T> {
    tiles
        .iter()
        .map(|t| T::from(BoardTileFields(t.clone())))
        .collect()
}

/// `rows` written over `current` row by row while they are the `same` things in the same order
/// (true). A new model would make its elements again, and a finger on one of them would lose
/// it: a drag stops, its lift is a tap on the new one.
fn update_rows<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: &[T],
    same: impl Fn(&T, &T) -> bool,
) -> bool {
    let Some(vm) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return false;
    };
    let is_same = vm.row_count() == rows.len()
        && rows
            .iter()
            .enumerate()
            .all(|(i, r)| vm.row_data(i).is_some_and(|old| same(&old, r)));
    if is_same {
        for (i, r) in rows.iter().enumerate() {
            if vm.row_data(i).as_ref() != Some(r) {
                vm.set_row_data(i, r.clone());
            }
        }
    }
    is_same
}

/// A page of the widget in Slint's struct.
macro_rules! widget_face {
    ($m:ident, $v:expr) => {{
        let v: &widgets::WidgetView = $v;
        let rows: Vec<$m::WidgetRow> = v
            .rows
            .iter()
            .map(|r| $m::WidgetRow {
                key: r.key.as_str().into(),
                left: r.left.as_str().into(),
                text: r.text.as_str().into(),
                right: r.right.as_str().into(),
                note: r.note.as_str().into(),
                change: r.change.as_str().into(),
                trend: r.trend as i32,
                curve: widgets::curve_path(&r.curve).into(),
            })
            .collect();
        let h = v.hero.clone().unwrap_or_default();
        let live = v.live.clone().unwrap_or_default();
        $m::WidgetFace {
            kind: v.kind.key().into(),
            title: v.title.as_str().into(),
            aside: v.aside.as_str().into(),
            rows: model!(rows),
            columns: v.columns,
            hero: $m::WeatherHero {
                shown: v.hero.is_some(),
                label: h.label.into(),
                kind: h.kind.into(),
                temp: h.temp.into(),
                range: h.range.into(),
            },
            live_shown: v.live.is_some(),
            live: $m::WidgetRow {
                key: live.key.into(),
                left: live.left.into(),
                text: live.text.into(),
                right: live.right.into(),
                note: live.note.into(),
                trend: live.trend as i32,
                ..Default::default()
            },
        }
    }};
}

/// Two rows of the board are the same tile: same place, kind and name (another page's tile at
/// the same place is another one).
macro_rules! same_tile {
    () => {
        |a, b| {
            (a.id, a.x, a.y, a.w, a.h) == (b.id, b.x, b.y, b.w, b.h)
                && a.kind == b.kind
                && a.name == b.name
        }
    };
}

/// A tile for `From` into the generated struct (one per renderer module).
pub struct BoardTileFields(pub board::draw::TileDraw);

/// Words of `Words` (ui/state/words.slint) and their keys in locales/*.toml (`[text]`).
macro_rules! words {
    ($w:ident, $f:ident, $($k:ident),* $(,)?) => {
        $w { $($k: $f(stringify!($k)).into(),)* }
    };
}

/// The days of a forecast as the generated rows (one type per renderer module).
macro_rules! forecast_rows {
    ($m:ident, $rows:expr) => {
        $rows
            .iter()
            .map(|r| $m::ForecastRow {
                day: r.day.as_str().into(),
                kind: r.kind.as_str().into(),
                condition: r.condition.as_str().into(),
                high: r.high.as_str().into(),
                low: r.low.as_str().into(),
                rain: r.rain.as_str().into(),
            })
            .collect::<Vec<_>>()
    };
}

macro_rules! model {
    ($v:expr) => {
        ModelRc::new(VecModel::from($v))
    };
}

/// Writes `rows` over the ones the screen has, only where they changed. A new model (returned to
/// be set) only when they are more or fewer: with it every row is made again, drawn again, and
/// what moved in it starts over.
pub(super) fn rewrite<T: Clone + PartialEq + 'static>(
    shown: &ModelRc<T>,
    rows: Vec<T>,
) -> Option<ModelRc<T>> {
    if shown.row_count() != rows.len() {
        return Some(model!(rows));
    }
    for (i, row) in rows.into_iter().enumerate() {
        if shown.row_data(i).as_ref() != Some(&row) {
            shown.set_row_data(i, row);
        }
    }
    None
}

/// How far into a turn of `turn` milliseconds Slint's clock is (0 to 1): `Motion.part` of
/// design/tokens.slint. Not `animation-tick()`: asking for it makes the loop of platform_fb.rs
/// wait a whole frame, late for the timers.
fn part_of_turn(turn: i64) -> f32 {
    use i_slint_core::{animations::current_tick, properties::evaluate_no_tracking};
    let turn = turn.max(1) as u64;
    (evaluate_no_tracking(current_tick).as_millis() % turn) as f32 / turn as f32
}

macro_rules! impl_screen {
    ($m:ident) => {
        impl Screen for $m::CompanionWindow {
            fn create() -> Result<Self, slint::PlatformError> {
                let ui = $m::CompanionWindow::new()?;
                ui.global::<$m::Motion>().on_part(part_of_turn);
                let pictures = std::cell::RefCell::new(picture::Pictures::default());
                let fit = ui.global::<$m::Fit>();
                fit.on_picture(move |image, w, h, radius, keep| {
                    pictures.borrow_mut().get(image, w, h, radius, keep)
                });
                Ok(ui)
            }
            fn window(&self) -> &slint::Window {
                ComponentHandle::window(self)
            }
            fn run(&self) -> Result<(), slint::PlatformError> {
                ComponentHandle::run(self)
            }
            fn set_wide_stage(&self, on: bool) {
                self.global::<$m::Grid>().set_wide_stage(on);
            }
            fn set_lamp(&self, i: Image) {
                $m::CompanionWindow::set_lamp(self, i)
            }
            fn set_lamp_rect(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_lamp_x(self, x);
                $m::CompanionWindow::set_lamp_y(self, y);
                $m::CompanionWindow::set_lamp_w(self, w);
                $m::CompanionWindow::set_lamp_h(self, h);
            }
            fn on_tap(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_tap(f)
            }
            fn on_back_pressed(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_back(f)
            }
            fn set_wifi_level(&self, level: i32) {
                self.global::<$m::Status>().set_wifi_level(level)
            }
            fn set_screen_size(&self, w: f32, h: f32) {
                $m::CompanionWindow::set_screen_width(self, w);
                $m::CompanionWindow::set_screen_height(self, h);
            }
            fn set_scale(&self, scale: f32) {
                let small = fit::small_panel();
                self.global::<$m::Layout>().set_small_panel(small);
                let fit = self.global::<$m::Fit>();
                fit.set_resample(fit::resample());
                fit.set_scale(scale);
            }
            fn on_switch_layout(&self, f: impl Fn(bool) + 'static) {
                self.global::<$m::Layout>().on_switch(f)
            }
            fn get_small_wanted(&self) -> bool {
                $m::CompanionWindow::get_small_wanted(self)
            }
            fn apply_layout(&self, small: bool) -> bool {
                let layout = self.global::<$m::Layout>();
                if layout.get_small() == small {
                    return false;
                }
                let Some(to) = fit::take_layout(small) else {
                    return false;
                };
                log::debug!(
                    "layout: {} at scale {:.3}",
                    if small { "small" } else { "desk" },
                    to.scale
                );
                let window = ComponentHandle::window(self);
                let size = window.size();
                window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: to.scale,
                });
                window.set_size(size);
                layout.set_small(small);
                self.set_screen_size(to.width, to.height);
                self.global::<$m::Fit>().set_scale(to.scale);
                platform_fb::draw_whole();
                window.request_redraw();
                true
            }
            state::app::methods!($m);
            state::stage::methods!($m);
            state::timers::methods!($m);
            state::settings::methods!($m);
            state::home::methods!($m);
            state::widget_pages::methods!($m);
            state::lists::methods!($m);
            state::recipe::methods!($m);
            state::panel::methods!($m);
            state::ask::methods!($m);
            state::pin::methods!($m);
            state::player::methods!($m);
            state::chat::methods!($m);
            state::brain::methods!($m);
            state::agenda::methods!($m);
            state::intercom::methods!($m);
            state::radio::methods!($m);
            state::sounds::methods!($m);
            state::setup::methods!($m);
            state::music::methods!($m);
            state::control::methods!($m);
            state::camera::methods!($m);
            state::house_camera::methods!($m);
            state::update::methods!($m);
            state::poses::methods!($m);
            state::mirror::methods!($m);
            state::board::methods!($m);
            state::ha::methods!($m);
        }
    };
}

impl From<BoardTileFields> for sw::BoardTileData {
    fn from(BoardTileFields(t): BoardTileFields) -> Self {
        sw::BoardTileData {
            id: t.index as i32,
            x: t.x as i32,
            y: t.y as i32,
            w: t.w as i32,
            h: t.h as i32,
            kind: t.kind.into(),
            state: t.state.into(),
            icon: t.icon.into(),
            name: t.name.into(),
            value: t.value.into(),
            status: t.status.into(),
            range: t.range.into(),
            level: t.level,
            curve: t.curve.into(),
            tappable: t.tappable,
            holds: t.holds,
        }
    }
}

impl_screen!(sw);
