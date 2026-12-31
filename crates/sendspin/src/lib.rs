// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Sendspin, the synchronized playback protocol of Music Assistant, from the player's side.
//!
//! The wire is the one Music Assistant 2.11 speaks (aiosendspin 14.0, the specification at
//! `1.0.0-rc2`, <https://github.com/Sendspin/spec>). Nothing here opens a socket, a sound card or
//! a thread: bytes and the time go in, bytes and events come out, so that everything is tested as
//! plain functions and the body decides how to run it.
//!
//! Everything read here comes from the network, before anybody was authenticated: every length has
//! a limit, and what is malformed closes the connection. It never panics.

pub mod admit;
pub mod conn;
pub mod fake_server;
pub mod keys;
pub mod msg;
pub mod noise;
pub mod session;
pub mod store;
pub mod sync;
pub mod time;
pub mod ws;
