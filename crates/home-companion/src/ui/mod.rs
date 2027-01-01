// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The companion screen: crates/home-companion/ui/companion.slint compiled once by build.rs, with
//! fonts and icons embedded as files, for both renderers (`gpu` is the same module as `sw`).
//! [`Screen`] is what the body uses of the generated `CompanionWindow`; every other piece of UI
//! code is generic over it.

pub mod agenda;
pub mod anim;
pub mod backlight;
pub mod board;
pub(crate) mod bridge;
pub mod camera;
pub mod capture;
pub mod cards;
pub mod control;
pub mod dawn;
pub mod fit;
pub mod house;
pub mod house_camera;
pub mod intercom_view;
pub mod keycombo;
pub mod lamp;
pub mod later;
pub mod light;
pub mod lists;
pub mod mirror;
pub mod mirror_video;
pub mod next;
pub mod picture;
pub mod platform_fb;
pub mod radio_view;
pub mod recipe;
pub mod remote_input;
pub mod renderer;
pub mod restart;
pub mod screen;
mod screen_trait;
pub mod sensors;
pub mod sounds_view;
#[cfg(test)]
mod spinner_tests;
mod stage;
pub mod touch;
mod views;
pub mod weather;
pub mod webview;
pub mod widgets;
pub use bridge::BoardTileFields;
pub use screen_trait::Screen;
pub use views::{
    AlarmLineView, CardView, HaLine, HaPageView, IntercomWindow, MemoriesView, MemoryLine,
    MusicView, PinView, PlayerView, PoseRowData, RecipeView, RoomLockView, SettingsView,
    TimerLineView, UpdateStepView, UpdateView, UsageView, VolumeMoreView,
};

use slint::{Color, ComponentHandle, Image, Model, ModelRc, VecModel};

pub mod sw {
    #![allow(clippy::all)]
    include!(concat!(env!("OUT_DIR"), "/companion.rs"));
}

/// The GPU path uses the same generated code (femtovg reads the embedded fonts and icons).
#[cfg(feature = "gpu")]
pub mod gpu {
    pub use super::sw::*;
}
