// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The methods of [`Screen`](super::Screen) over each state group of the screen: one file per file
//! of ui/state/, a macro because they are written over the types Slint generates.

pub(super) mod agenda;
pub(super) mod app;
pub(super) mod ask;
pub(super) mod board;
pub(super) mod brain;
pub(super) mod camera;
pub(super) mod chat;
pub(super) mod control;
pub(super) mod ha;
pub(super) mod home;
pub(super) mod house_camera;
pub(super) mod intercom;
pub(super) mod lists;
pub(super) mod mirror;
pub(super) mod music;
pub(super) mod panel;
pub(super) mod pin;
pub(super) mod player;
pub(super) mod poses;
pub(super) mod radio;
pub(super) mod recipe;
pub(super) mod settings;
pub(super) mod setup;
pub(super) mod sounds;
pub(super) mod stage;
pub(super) mod timers;
pub(super) mod update;
pub(super) mod widget_pages;

/// The state groups by name, for the tests that look at what the screen shows:
/// `ui.screen.radio().get_radio_on()`.
#[cfg(test)]
pub(crate) mod by_name {
    use crate::ui::sw;
    use slint::ComponentHandle;

    macro_rules! states {
        ($($name:ident: $state:ident,)*) => {
            pub(crate) trait States {
                $(fn $name(&self) -> sw::$state<'_>;)*
            }
            impl States for sw::CompanionWindow {
                $(fn $name(&self) -> sw::$state<'_> {
                    self.global::<sw::$state>()
                })*
            }
        };
    }
    states! {
        app: AppState,
        board: BoardState,
        home: HomeState,
        house_camera: HouseCameraState,
        widget_pages: WidgetPagesState,
        panel: PanelState,
        pin: PinState,
        player: PlayerState,
        brain: BrainState,
        agenda: AgendaState,
        ha: HaState,
        setup: SetupState,
        update: UpdateState,
        ask: AskState,
        intercom: IntercomState,
        timers: TimersState,
        control: ControlState,
        music: MusicState,
        radio: RadioState,
        recipe: RecipeState,
        sounds: SoundsState,
        settings: SettingsState,
    }
}
