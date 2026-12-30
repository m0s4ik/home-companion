// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Who answers: a test for each case, then many rounds on a network that loses,
//! delays and reorders ([`sim`]).

use super::*;
use wire::Kind::{Claim, Here, Won};

mod sim;

/// Millisecond `n` of a test.
pub(super) fn at(t0: Instant, n: u64) -> Instant {
    t0 + Duration::from_millis(n)
}

pub(super) fn heard(db10: i16) -> Detected {
    Detected {
        score: Score {
            db10,
            flags: 0,
            word: -20.0,
            now: -60.0,
            room: -60.0,
        },
        bonus: 0,
        busy: false,
        checking: true,
    }
}

fn unchecked(db10: i16) -> Detected {
    Detected {
        checking: false,
        ..heard(db10)
    }
}

const ANSWER: Out = Out::Answer { late: false };
const LATE: Out = Out::Answer { late: true };
const ELSEWHERE: Out = Out::Quiet(Why::Elsewhere);

/// Two devices (ids 1 and 2) that know of each other; what one sends is given to the other only
/// by the test.
struct Two {
    t0: Instant,
    d: [Nearest; 2],
}

impl Two {
    fn new() -> Two {
        let t0 = Instant::now();
        let mut two = Two {
            t0,
            d: [1, 2].map(|id| Nearest::new(id, "okay_alfred")),
        };
        for i in 0..2 {
            two.on(i, 0, In::Link(true));
            two.meet(i);
        }
        two
    }

    fn meet(&mut self, i: usize) {
        let here = self.d[1 - i].here(true, false);
        self.on(i, 0, In::Msg(here));
        assert_eq!(self.d[i].others(self.t0), 1);
    }

    /// At millisecond `ms` of the word (a minute after they met). An answer starts, and what is
    /// then said of it comes before it here.
    fn on(&mut self, i: usize, ms: u64, what: In) -> Vec<Out> {
        let mut out = Vec::new();
        let now = at(self.t0, 60_000 + ms);
        self.d[i].step(now, what, &mut out);
        if matches!(out.last(), Some(Out::Answer { .. })) {
            let answer = out.pop().unwrap();
            self.d[i].step(now, In::Started(true), &mut out);
            out.push(answer);
        }
        out
    }

    fn deadline(&self, i: usize) -> Option<u64> {
        let d = self.d[i].deadline()?;
        Some((d - at(self.t0, 60_000)).as_millis() as u64)
    }

    fn checked(&mut self, i: usize, ms: u64, kept: bool) -> Vec<Out> {
        self.on(i, ms, In::Checked { kept })
    }

    /// Both detect: 0 with `a`, 1 with `b`, 10 ms later; their claims.
    fn both(&mut self, a: Detected, b: Detected) -> (Msg, Msg) {
        let a = sent(&self.on(0, 0, In::Detected(a)), Claim);
        let b = sent(&self.on(1, 10, In::Detected(b)), Claim);
        (a, b)
    }

    fn both_told(&mut self, a: Detected, b: Detected) {
        let (a, b) = self.both(a, b);
        assert_eq!(self.on(0, 40, In::Msg(b)), []);
        assert_eq!(self.on(1, 40, In::Msg(a)), []);
    }
}

fn sent(out: &[Out], kind: Kind) -> Msg {
    out.iter()
        .find_map(|o| match o {
            Out::Send(m) if m.kind == kind => Some(m.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {kind:?} in {out:?}"))
}

#[test]
fn a_device_alone_sends_nothing_and_does_not_wait() {
    let t0 = Instant::now();
    for link in [true, false] {
        let mut d = Nearest::new(1, "okay_alfred");
        let mut out = Vec::new();
        d.step(t0, In::Link(link), &mut out);
        d.step(t0, In::Detected(unchecked(300)), &mut out);
        assert_eq!(out, [ANSWER], "without a check: at once");
        out.clear();
        d.step(at(t0, 10_000), In::Detected(heard(300)), &mut out);
        assert_eq!((out.as_slice(), d.deadline()), ([].as_slice(), None));
        d.step(at(t0, 10_400), In::Checked { kept: true }, &mut out);
        assert_eq!(out, [ANSWER]);
    }
}

#[test]
fn two_hear_it_and_the_better_one_answers_with_no_wait() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 390, true), [], "the other hears better");
    assert_eq!(t.deadline(1), Some(1510));
    let out = t.checked(0, 400, true);
    assert_eq!(out[1..], [ANSWER], "as soon as its check ends");
    let won = sent(&out, Won);
    assert_eq!((won.from, won.age_ms), (1, 400));
    assert_eq!(t.on(1, 430, In::Msg(won)), [ELSEWHERE]);
    assert_eq!(t.deadline(1), None);
}

#[test]
fn the_winner_may_be_known_before_ones_own_check_ends() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    let won = sent(&t.checked(0, 300, true), Won);
    assert_eq!(t.on(1, 330, In::Msg(won)), [ELSEWHERE]);
    assert_eq!(t.checked(1, 400, true), [], "its check is of no use now");
}

#[test]
fn only_one_hears_it() {
    let mut t = Two::new();
    t.on(0, 0, In::Detected(heard(100)));
    assert_eq!(t.checked(0, 400, true)[1..], [ANSWER]);
}

#[test]
fn without_a_check_the_claims_are_waited_for() {
    // The other says nothing: a quarter of a second.
    let mut t = Two::new();
    assert_eq!(t.on(0, 0, In::Detected(unchecked(300))).len(), 1);
    assert_eq!(t.deadline(0), Some(250));
    assert_eq!(t.on(0, 249, In::Tick), []);
    assert_eq!(t.on(0, 250, In::Tick)[1..], [ANSWER]);
    // It claims less: no reason to wait on.
    let mut t = Two::new();
    let (_, b) = t.both(unchecked(300), unchecked(200));
    assert_eq!(t.on(0, 40, In::Msg(b))[1..], [ANSWER]);
}

#[test]
fn the_better_one_checks_twice() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 400, true), []);
    assert_eq!(t.on(1, 800, In::Tick), []);
    let won = sent(&t.checked(0, 810, true), Won);
    assert_eq!(t.on(1, 840, In::Msg(won)), [ELSEWHERE]);
}

#[test]
fn the_better_one_drops_it_and_the_other_answers_at_once() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 400, true), []);
    let out = t.checked(0, 800, false);
    assert_eq!(out[1..], [Out::Quiet(Why::Dropped)]);
    let gone = sent(&out, Kind::Out);
    assert_eq!(t.on(1, 830, In::Msg(gone))[1..], [ANSWER]);
}

#[test]
fn both_drop_it() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    for i in 0..2 {
        let out = t.checked(i, 400, false);
        assert_eq!(out[1..], [Out::Quiet(Why::Dropped)]);
        let gone = sent(&out, Kind::Out);
        assert_eq!(t.on(1 - i, 430, In::Msg(gone)), []);
    }
}

#[test]
fn claims_lost_both_answer_and_the_worse_gives_way() {
    let mut t = Two::new();
    t.both(heard(300), heard(200));
    let a = sent(&t.checked(0, 400, true), Won);
    let b = sent(&t.checked(1, 410, true), Won);
    assert_eq!(t.on(0, 440, In::Msg(b)), [], "a worse one: never");
    assert_eq!(t.on(1, 440, In::Msg(a)), [Out::Quiet(Why::GaveWay)]);
}

#[test]
fn no_giving_way_once_something_was_done_or_a_second_has_passed() {
    let mut t = Two::new();
    t.both(heard(300), heard(200));
    let a = sent(&t.checked(0, 400, true), Won);
    t.checked(1, 410, true);
    t.on(1, 420, In::Cancelled);
    assert_eq!(t.on(1, 440, In::Msg(a)), []);

    let mut t = Two::new();
    t.both(heard(300), heard(200));
    let a = sent(&t.checked(0, 400, true), Won);
    t.checked(1, 410, true);
    assert_eq!(t.on(1, 1411, In::Msg(a)), []);
}

#[test]
fn the_winners_word_lost_the_other_answers_late() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 400, true), []);
    assert_eq!(t.on(1, 1509, In::Tick), []);
    assert_eq!(t.on(1, 1510, In::Tick)[1..], [LATE]);
}

#[test]
fn a_check_that_ends_after_the_wait_answers_at_once() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.deadline(1), None, "the check has its own time limit");
    assert_eq!(t.checked(1, 2000, true)[1..], [LATE]);
}

#[test]
fn the_link_down_each_answers_by_itself() {
    let mut t = Two::new();
    t.on(1, 0, In::Link(false));
    assert_eq!(t.on(1, 10, In::Detected(heard(200))), []);
    assert_eq!(t.checked(1, 400, true), [ANSWER]);
    // Down while a better one is waited for.
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 400, true), []);
    assert_eq!(t.on(1, 500, In::Link(false)), [ANSWER]);
}

#[test]
fn a_draw_goes_to_the_lower_id() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(300));
    assert_eq!(t.checked(1, 300, true), []);
    assert_eq!(t.checked(0, 400, true)[1..], [ANSWER]);
}

#[test]
fn a_device_that_rings_wins_unless_the_other_hears_much_better() {
    let rings = Detected {
        bonus: BONUS,
        ..heard(200)
    };
    for (other, first) in [(255, true), (265, false)] {
        let mut t = Two::new();
        t.both_told(rings, heard(other));
        let out = t.checked(0, 400, true);
        assert_eq!(out.last() == Some(&ANSWER), first, "{other}");
    }
}

#[test]
fn a_busy_device_takes_the_word_or_leaves_it() {
    let busy = Detected {
        bonus: BONUS,
        busy: true,
        ..unchecked(200)
    };
    // The best: it says so and goes on with what it does.
    let mut t = Two::new();
    let (a, b) = t.both(busy, heard(250));
    assert_eq!(a.flags & BUSY, BUSY);
    t.on(1, 40, In::Msg(a));
    let out = t.on(0, 40, In::Msg(b));
    assert_eq!(out[1..], [Out::Quiet(Why::Busy)]);
    assert_eq!(t.on(1, 70, In::Msg(sent(&out, Won))), [ELSEWHERE]);
    // Another hears much better and then is not heard of: no "I answer" in doubt.
    let mut t = Two::new();
    t.both_told(busy, heard(400));
    let out = t.on(0, 1500, In::Tick);
    assert_eq!(out[1..], [ELSEWHERE]);
    sent(&out, Kind::Out);
    // Alone: as today, the word is ignored.
    let mut d = Nearest::new(1, "okay_alfred");
    let mut out = Vec::new();
    d.step(Instant::now(), In::Detected(busy), &mut out);
    assert_eq!(out, [Out::Quiet(Why::Busy)]);
}

#[test]
fn stop_and_the_talk_button_withdraw_the_claim() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 400, true), []);
    let gone = sent(&t.on(0, 410, In::Cancelled), Kind::Out);
    assert_eq!(
        t.checked(0, 420, true),
        [],
        "the check finds nothing waiting"
    );
    assert_eq!(t.on(1, 440, In::Msg(gone))[1..], [ANSWER]);
    // After the answer there is nothing to withdraw.
    assert_eq!(t.on(1, 500, In::Cancelled), []);
}

#[test]
fn a_device_that_takes_no_part_is_not_waited_for() {
    for here in [
        Nearest::new(2, "okay_alfred").here(false, false),
        Nearest::new(2, "okay_alfred").here(true, true),
        Nearest::new(2, "okay_nabu").here(true, false),
    ] {
        let mut d = Nearest::new(1, "okay_alfred");
        let mut out = Vec::new();
        let t0 = Instant::now();
        d.step(t0, In::Link(true), &mut out);
        d.step(t0, In::Msg(here), &mut out);
        assert_eq!(d.others(t0), 0);
        d.step(t0, In::Detected(unchecked(300)), &mut out);
        assert_eq!(out, [ANSWER]);
    }
    // One not heard of for long is gone too.
    let t = Two::new();
    assert_eq!(t.d[0].others(at(t.t0, 25 * 60_000)), 1);
    assert_eq!(t.d[0].others(at(t.t0, 60_000 + 25 * 60_000 + 1)), 0);
}

#[test]
fn who_detects_late_keeps_silent() {
    let mut t = Two::new();
    t.on(0, 0, In::Detected(heard(200)));
    let won = sent(&t.checked(0, 400, true), Won);
    t.on(1, 430, In::Msg(won));
    // Even hearing better: the other listens already.
    assert_eq!(t.on(1, 900, In::Detected(heard(300))), [ELSEWHERE]);
}

#[test]
fn what_was_said_of_an_earlier_word_does_not_count() {
    let mut t = Two::new();
    let (a, _) = t.both(heard(300), heard(200));
    t.on(1, 40, In::Msg(a));
    let won = sent(&t.checked(0, 400, true), Won);
    // Its "I answer" comes seconds later, when the word is said again and only heard here.
    t.on(1, 5000, In::Detected(heard(200)));
    assert_eq!(t.on(1, 5010, In::Msg(won)), []);
    assert_eq!(t.checked(1, 5400, true)[1..], [ANSWER]);
}

#[test]
fn what_was_held_up_on_the_way_does_not_count() {
    let mut t = Two::new();
    let claim = sent(&t.on(0, 0, In::Detected(heard(300))), Claim);
    let won = sent(&t.checked(0, 400, true), Won);
    // The network stops for seconds and gives both at once, as the word is said again.
    sent(&t.on(1, 5000, In::Detected(heard(200))), Claim);
    t.on(1, 5010, In::Msg(claim));
    assert_eq!(t.on(1, 5011, In::Msg(won.clone())), []);
    assert_eq!(t.checked(1, 5400, true)[1..], [ANSWER]);
    // The claim lost, the other alone: it left 400 ms after a word that was not this one.
    let mut t = Two::new();
    t.on(1, 5000, In::Msg(won));
    assert_eq!(t.on(1, 5700, In::Detected(heard(200))).len(), 1);
}

#[test]
fn a_withdrawal_that_overtakes_its_claim_holds() {
    let mut t = Two::new();
    let (a, _) = t.both(heard(300), heard(200));
    let gone = sent(&t.checked(0, 100, false), Kind::Out);
    t.on(1, 120, In::Msg(gone));
    t.on(1, 130, In::Msg(a));
    assert_eq!(t.checked(1, 400, true)[1..], [ANSWER]);
}

#[test]
fn the_devices_counted_are_limited_and_met_once() {
    let mut p = Peers::default();
    let t0 = Instant::now();
    let here = |id: u64| Msg {
        kind: Here,
        ..Nearest::new(id, "okay_alfred").here(true, false)
    };
    assert!(p.heard(&here(1), t0), "a new one wants a here back");
    assert!(!p.heard(&here(1), t0));
    for id in 2..40 {
        let later = t0 + Duration::from_millis(id);
        assert!(p.heard(&here(id), later));
    }
    assert_eq!(p.present(t0).count(), PEERS_MAX);
    // The last ones heard of.
    assert!(p.0.iter().all(|p| p.id >= 24));
}

#[test]
fn a_device_says_that_it_is_here() {
    let t0 = Instant::now();
    let mut d = Nearest::new(1, "okay_alfred");
    let tell = |d: &mut Nearest, s: u64, off| {
        d.introduce(t0 + Duration::from_secs(s), off)
            .map(|m| (m.kind, m.flags))
    };
    let step = |d: &mut Nearest, s: u64, what| {
        d.step(t0 + Duration::from_secs(s), what, &mut Vec::new());
    };
    assert_eq!(tell(&mut d, 0, false), None, "to nobody");
    step(&mut d, 1, In::Link(true));
    assert_eq!(tell(&mut d, 1, false), Some((Here, 0)));
    assert_eq!(tell(&mut d, 2, false), None);
    // A new device; the same one again.
    let other = Nearest::new(2, "okay_alfred").here(true, false);
    step(&mut d, 2, In::Msg(other.clone()));
    assert_eq!(tell(&mut d, 2, false), None, "in a moment");
    assert_eq!(tell(&mut d, 3, false), Some((Here, 0)));
    step(&mut d, 6, In::Msg(other));
    assert_eq!(tell(&mut d, 6, false), None);
    // The microphone goes off; ten minutes pass; the link comes back.
    assert_eq!(tell(&mut d, 10, true), Some((Here, wire::MIC_OFF)));
    assert_eq!(tell(&mut d, 609, true), None);
    assert_eq!(tell(&mut d, 610, true), Some((Here, wire::MIC_OFF)));
    step(&mut d, 611, In::Link(false));
    assert_eq!(tell(&mut d, 1300, true), None);
    step(&mut d, 1301, In::Link(true));
    assert_eq!(tell(&mut d, 1301, false), Some((Here, 0)));
}

/// The best one cannot listen when its turn comes: it says so, and the other answers.
#[test]
fn who_could_not_start_leaves_it_to_the_other() {
    let mut t = Two::new();
    t.both_told(heard(300), heard(200));
    assert_eq!(t.checked(1, 390, true), []);
    let now = at(t.t0, 60_400);
    let mut out = Vec::new();
    t.d[0].step(now, In::Checked { kept: true }, &mut out);
    assert_eq!(out, [ANSWER], "nothing said yet");
    t.d[0].step(now, In::Started(false), &mut out);
    let gone = sent(&out[1..], wire::Kind::Out);
    assert_eq!(t.on(1, 440, In::Msg(gone))[1..], [ANSWER]);
}

#[test]
fn ones_own_message_that_comes_back_measures_the_bus() {
    let mut t = Two::new();
    let claim = sent(&t.on(0, 0, In::Detected(heard(300))), Claim);
    let won = sent(&t.checked(0, 400, true), Won);
    let back = |i: usize, m, ms: u64| t.d[i].echo(m, at(t.t0, 60_000 + ms));
    assert_eq!(back(0, &claim, 30), Some(Duration::from_millis(30)));
    assert_eq!(back(0, &won, 425), Some(Duration::from_millis(25)));
    assert_eq!(back(1, &won, 425), None, "another's");
}
