// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The conversation on a small panel: its actions under a finger.

use super::layout::apart;
use super::*;

/// What a tap asks of the core, the sound of the touch aside.
fn tapped(s: &mut layout::Small, x: f32, y: f32) -> Vec<UiEvent> {
    while s.rx.try_recv().is_ok() {}
    s.tap(x, y);
    (s.rx.try_iter())
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::Tap) => None,
            CoreEvent::Ui(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// Stop in the middle while he listens, thinks and answers, "False alarm" under it until he answers;
/// after an error the gold "Talk" is there.
#[test]
fn the_actions_of_a_conversation_on_a_small_panel() {
    let cases = [
        ("listening", UiEvent::Stop, Some(UiEvent::FalseWake)),
        ("thinking", UiEvent::Stop, Some(UiEvent::FalseWake)),
        ("speaking", UiEvent::Stop, None),
        ("error", UiEvent::Talk, None),
    ];
    for (state, middle, last) in cases {
        apart(move || {
            let mut s = headless_small(state);
            assert!(s.is_small(), "{state}");
            assert_eq!(tapped(&mut s, 872.0, 240.0), [middle], "{state}");
            let last: Vec<UiEvent> = last.into_iter().collect();
            assert_eq!(tapped(&mut s, 872.0, 400.0), last, "{state}");
            assert_eq!(tapped(&mut s, 872.0, 80.0), [], "{state}");
        });
    }
}
