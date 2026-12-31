// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Why a command for later could not be set, found or cancelled.

use super::*;

/// Why a command for later was not made, read or taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The user behind the token may not make automations.
    NotAdmin,
    /// Home Assistant takes the automation and does not load it.
    NotLoaded,
    /// Home Assistant's time zone is another one.
    TimeZone,
    /// [`MAX_WAITING`].
    Limit,
    /// Its time went by before the answer.
    Past,
    /// The PIN of the room lock is needed.
    Pin,
    /// Never controlled by voice.
    Never,
    /// Changed by hand in Home Assistant.
    Edited,
    /// Not there: it ran, or somebody cancelled it; for a device, not exposed any more.
    Gone,
    /// Home Assistant said no.
    Refused,
    /// Home Assistant did not answer, or cannot be read.
    Unreachable,
}

impl Why {
    /// The `code` of an answer to the body, the `why` of its event: the body has the words.
    pub fn code(self) -> &'static str {
        match self {
            Why::NotAdmin => "not_admin",
            Why::NotLoaded => "not_loaded",
            Why::TimeZone => "time_zone",
            Why::Limit => "limit",
            Why::Past => "past",
            Why::Pin => "pin",
            Why::Never => "never",
            Why::Edited => "edited",
            Why::Gone => "gone",
            Why::Refused => "refused",
            Why::Unreachable => "unreachable",
        }
    }
}

/// [`Why`], with what the model reads (and says in the user's language).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub why: Why,
    pub text: String,
}

pub(super) fn trouble(why: Why, text: impl Into<String>) -> Trouble {
    Trouble {
        why,
        text: text.into(),
    }
}

pub(super) fn not_admin() -> Trouble {
    trouble(
        Why::NotAdmin,
        "nothing was done: commands for later are automations of Home Assistant, and only an \
         administrator may make, read or delete them. This device is linked to Home Assistant with \
         a user who is not one: tell the user to link it again as an administrator",
    )
}

pub(super) fn unreachable(e: impl std::fmt::Display) -> Trouble {
    trouble(Why::Unreachable, format!("{e}"))
}

pub(super) fn starting() -> Trouble {
    unreachable("nothing was done: Home Assistant is still starting, in a minute it will answer")
}

pub(super) fn never() -> Trouble {
    trouble(Why::Never, NEVER_NOTE)
}

pub(super) fn gone() -> Trouble {
    trouble(
        Why::Gone,
        "no such command for later: it ran, or was cancelled already (list_jobs says what there is)",
    )
}
