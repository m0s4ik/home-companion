// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A tile touched, until Home Assistant tells its new state.

use super::*;

/// After a tap the tile waits this long for Home Assistant's new state; a failure shows this
/// long.
pub const PENDING_FOR: Duration = Duration::from_secs(4);

pub const FAILED_FOR: Duration = Duration::from_secs(3);

/// A tile's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileState {
    Off,
    On,
    /// Tapped, waiting for Home Assistant's new state (at most [`PENDING_FOR`]).
    Pending,
    Unavailable,
    /// The call failed ([`FAILED_FOR`]).
    Failed,
    /// Home Assistant is not reachable: the last state known, dimmed, not tappable ([`away`]).
    Stale,
}

/// Taps waiting for their new state, and calls that failed.
#[derive(Debug, Clone, Default)]
pub struct Pending {
    pub(super) marks: HashMap<String, Mark>,
}

#[derive(Debug, Clone)]
pub(super) struct Mark {
    at: Instant,
    /// The state when tapped: another one is the answer.
    before: Option<State>,
    failed: bool,
    /// A level sent (0-100): the bar stays there until the entity reaches it (or the time is
    /// over), instead of going back to the old level while Home Assistant answers.
    level: Option<u8>,
}

impl Pending {
    /// A tap on the tile of `entity` sent its call.
    pub fn tapped(&mut self, entity: &str, states: &States, now: Instant) {
        self.sent(entity, states, None, now);
    }

    /// A call sent for the tile of `entity`; `level`: the level it sets (a level released, or
    /// its question answered Yes), shown until the entity is there.
    pub fn sent(&mut self, entity: &str, states: &States, level: Option<u8>, now: Instant) {
        self.marks.insert(
            entity.to_string(),
            Mark {
                at: now,
                before: states.by_id.get(entity).cloned(),
                failed: false,
                level,
            },
        );
    }

    /// The call of `entity` failed (Home Assistant refused it, or no link).
    pub fn failed(&mut self, entity: &str, now: Instant) {
        self.marks.insert(
            entity.to_string(),
            Mark {
                at: now,
                before: None,
                failed: true,
                level: None,
            },
        );
    }

    /// Pending or Failed now, else None.
    pub fn state_of(&self, entity: &str, states: &States, now: Instant) -> Option<TileState> {
        let m = self.marks.get(entity)?;
        let age = now.saturating_duration_since(m.at);
        if m.failed {
            return (age < FAILED_FOR).then_some(TileState::Failed);
        }
        let waits = match m.level {
            // A level: until the entity is there (one step off is there: Home Assistant's
            // brightness is 0-255).
            Some(l) => !states
                .by_id
                .get(entity)
                .and_then(|s| level_of(entity.split('.').next().unwrap_or(""), s))
                .is_some_and(|now| now.abs_diff(l) <= 1),
            None => states.by_id.get(entity) == m.before.as_ref(),
        };
        (age < PENDING_FOR && waits).then_some(TileState::Pending)
    }

    /// The level a waiting level call set (the bar shows it while it waits), else None.
    pub fn held_level(&self, entity: &str, states: &States, now: Instant) -> Option<u8> {
        let l = self.marks.get(entity)?.level?;
        (self.state_of(entity, states, now) == Some(TileState::Pending)).then_some(l)
    }

    /// Marks that no longer show go.
    pub fn prune(&mut self, states: &States, now: Instant) {
        let keep: Vec<String> = self
            .marks
            .keys()
            .filter(|e| self.state_of(e, states, now).is_some())
            .cloned()
            .collect();
        self.marks.retain(|e, _| keep.contains(e));
    }

    /// When the next mark ends by its time (the screen redraws then), if any.
    pub fn next_change(&self) -> Option<Instant> {
        self.marks
            .values()
            .map(|m| m.at + if m.failed { FAILED_FOR } else { PENDING_FOR })
            .min()
    }
}
