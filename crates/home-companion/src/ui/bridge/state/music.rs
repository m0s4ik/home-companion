// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `MusicState` (ui/state/music.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_music(&self, m: Option<&MusicView>) {
            let state = self.global::<$m::MusicState>();
            state.set_music_playing(m.is_some());
            if let Some(m) = m {
                state.set_music_title(m.title.as_str().into());
                state.set_music_artist(m.artist.as_str().into());
                state.set_music_album(m.album.as_str().into());
                state.set_music_source(m.source.as_str().into());
                state.set_music_has_next(!m.no_next);
                state.set_music_has_previous(!m.no_previous);
            }
        }
        fn set_music_cover(&self, cover: Option<Image>, paused: bool) {
            let state = self.global::<$m::MusicState>();
            state.set_music_cover(cover.unwrap_or_default());
            state.set_music_paused(paused);
        }
        fn on_music_toggle(&self, f: impl Fn() + 'static) {
            self.global::<$m::MusicState>().on_music_toggle(f)
        }
        fn set_music_timer(&self, minutes: i32, text: &str) {
            let state = self.global::<$m::MusicState>();
            state.set_music_timer(minutes);
            state.set_music_timer_text(text.into());
        }
        fn on_music_timer(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::MusicState>().on_music_timer_set(f)
        }
        fn on_music_next(&self, f: impl Fn() + 'static) {
            self.global::<$m::MusicState>().on_music_next(f)
        }
        fn on_music_previous(&self, f: impl Fn() + 'static) {
            self.global::<$m::MusicState>().on_music_previous(f)
        }
        fn set_music_spectrum(&self, bands: &[f32], peaks: &[f32]) {
            let state = self.global::<$m::MusicState>();
            state.set_music_bands(model!(bands.to_vec()));
            state.set_music_peaks(model!(peaks.to_vec()));
        }
        fn set_music_layout(&self, layout: i32) {
            self.global::<$m::MusicState>().set_music_layout(layout);
        }
    };
}
pub(in crate::ui::bridge) use methods;
