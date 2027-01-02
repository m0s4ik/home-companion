// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `RadioState` (ui/state/radio.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_radio(&self, on: bool, p: &radio_view::RadioPage) {
            let to = self.global::<$m::RadioState>();
            let st = |v: &radio_view::StationView| $m::RadioStation {
                key: v.key.as_str().into(),
                initials: v.initials.as_str().into(),
                name: v.name.as_str().into(),
                longest_word: radio_view::longest_word(&v.name).into(),
                detail: v.detail.as_str().into(),
                playing: v.playing,
                favourite: v.favourite,
            };
            let favs: Vec<$m::RadioStation> = p.favourites.iter().map(st).collect();
            to.set_radio_on(on);
            to.set_radio_empty(p.empty);
            to.set_radio_now(st(&p.now));
            to.set_radio_subtitle(p.subtitle.as_str().into());
            to.set_radio_detail(p.detail.as_str().into());
            to.set_radio_state(p.state.as_str().into());
            to.set_radio_sounding(p.sounding);
            to.set_radio_favourites(model!(favs));
            to.set_radio_bar(p.bar.as_str().into());
        }
        fn set_radio_offered(&self, radio: bool, sounds: bool, line: &str) {
            let to = self.global::<$m::RadioState>();
            to.set_radio_offered(radio);
            to.set_radio_tile(line.into());
            self.global::<$m::SoundsState>().set_sounds_offered(sounds);
        }
        fn set_stations(&self, p: &radio_view::StationsPage) {
            let to = self.global::<$m::RadioState>();
            let chips: Vec<slint::SharedString> =
                p.chips.iter().map(|c| c.as_str().into()).collect();
            let rows: Vec<$m::RadioStation> = p
                .rows
                .iter()
                .map(|v| $m::RadioStation {
                    key: v.key.as_str().into(),
                    initials: v.initials.as_str().into(),
                    name: v.name.as_str().into(),
                    longest_word: radio_view::longest_word(&v.name).into(),
                    detail: v.detail.as_str().into(),
                    playing: v.playing,
                    favourite: v.favourite,
                })
                .collect();
            to.set_stations_chips(model!(chips));
            to.set_stations_chosen(p.chosen as i32);
            to.set_stations_state(p.state.as_str().into());
            to.set_stations_rows(model!(rows));
        }
        fn set_news(&self, source: &str, rows: &[radio_view::NewsRow], on: bool, line: &str) {
            let to = self.global::<$m::RadioState>();
            let rows: Vec<$m::NewsRow> = rows
                .iter()
                .map(|r| $m::NewsRow {
                    key: r.key.as_str().into(),
                    name: r.name.as_str().into(),
                    detail: r.detail.as_str().into(),
                    on: r.on,
                })
                .collect();
            to.set_news_source(source.into());
            to.set_news_rows(model!(rows));
            to.set_news_on(on);
            to.set_news_line(line.into());
        }
        fn set_radio_notice(&self, line: &str) {
            self.global::<$m::RadioState>()
                .set_radio_notice(line.into());
        }
        fn on_radio_action(&self, f: impl Fn(String, String) + 'static) {
            self.global::<$m::RadioState>()
                .on_radio_action(move |a, k| f(a.into(), k.into()))
        }
    };
}
pub(in crate::ui::bridge) use methods;
