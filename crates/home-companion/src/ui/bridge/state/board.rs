// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `BoardState` (ui/state/board.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_board_home(&self, x: f32, y: f32) {
            let state = self.global::<$m::BoardState>();
            state.set_board_home_x(x);
            state.set_board_home_y(y);
        }
        fn set_board_home_shown(&self, shown: bool) {
            self.global::<$m::BoardState>().set_board_home_shown(shown)
        }
        fn get_board_home_shown(&self) -> bool {
            self.global::<$m::BoardState>().get_board_home_shown()
        }
        fn on_board_home_moved(&self, f: impl Fn(f32, f32) + 'static) {
            self.global::<$m::BoardState>().on_board_home_moved(f)
        }
        fn set_board(
            &self,
            title: &str,
            tiles: &[board::draw::TileDraw],
            index: usize,
            count: usize,
            empty: bool,
            hint: &str,
        ) {
            let state = self.global::<$m::BoardState>();
            let rows: Vec<$m::BoardTileData> = board_tiles(tiles);
            state.set_board_title(title.into());
            // A level sent while it drags redraws the board under the finger.
            let current = state.get_board_tiles();
            if !update_rows(&current, &rows, same_tile!()) {
                state.set_board_tiles(model!(rows));
            }
            state.set_board_index(index as i32);
            state.set_board_count(count as i32);
            state.set_board_empty(empty);
            state.set_board_hint(hint.into());
        }
        fn set_board_sides(&self, prev: &[board::draw::TileDraw], next: &[board::draw::TileDraw]) {
            let state = self.global::<$m::BoardState>();
            let prev: Vec<$m::BoardTileData> = board_tiles(prev);
            let next: Vec<$m::BoardTileData> = board_tiles(next);
            state.set_board_prev_tiles(model!(prev));
            state.set_board_next_tiles(model!(next));
        }
        fn set_board_held(&self, pull: f32, slide: f32) {
            let state = self.global::<$m::BoardState>();
            state.set_board_finger(true);
            state.set_board_pull(pull);
            state.set_board_slide(slide);
        }
        fn on_board_peek(&self, f: impl Fn() + 'static) {
            self.global::<$m::BoardState>().on_board_peek(f)
        }
        fn set_board_handle(&self, on: bool) {
            self.global::<$m::BoardState>().set_board_handle(on)
        }
        fn set_widget_tiles(&self, tiles: &[board::draw::TileDraw]) {
            let state = self.global::<$m::BoardState>();
            let rows: Vec<$m::BoardTileData> = board_tiles(tiles);
            let current = state.get_widget_tiles();
            if !update_rows(&current, &rows, same_tile!()) {
                state.set_widget_tiles(model!(rows));
            }
        }
        fn on_board_tapped(&self, f: impl Fn(String, i32) + 'static) {
            self.global::<$m::BoardState>()
                .on_board_tapped(move |w, i| f(w.into(), i))
        }
        fn on_board_level(&self, f: impl Fn(String, i32, i32, bool) + 'static) {
            self.global::<$m::BoardState>()
                .on_board_level(move |w, i, v, done| f(w.into(), i, v, done))
        }
        fn on_board_swiped(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::BoardState>().on_board_swiped(f)
        }
        fn on_board_edge(&self, f: impl Fn(String, f32) + 'static) {
            self.global::<$m::BoardState>()
                .on_board_edge(move |o, d| f(o.into(), d))
        }
    };
}
pub(in crate::ui::bridge) use methods;
