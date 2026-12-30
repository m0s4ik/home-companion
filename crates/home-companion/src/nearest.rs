// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! When several devices hear the wake word, only the one that heard it best answers.
//!
//! The devices talk over Home Assistant's event bus, as the intercom does: it crosses the
//! networks of the house, and needs no new port, key or dependency. Before anything is built on
//! it, [`ping`] measures how long an event takes to come back.

pub mod measure;
pub mod ping;
