// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Many words said in a house whose network loses, delays and reorders, always the same ones
//! (a fixed seed). What must hold: when the wake check of one device holds, somebody answers.

use super::*;
use std::collections::BTreeMap;

struct Rng(u64);

impl Rng {
    /// 0 to `n`, `n` included.
    fn to(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % (n + 1)
    }

    fn percent(&mut self, p: u64) -> bool {
        self.to(99) < p
    }
}

/// How bad things are.
#[derive(Debug, Clone, Copy)]
struct House {
    /// Messages lost, in 100, and twice delivered.
    loss: u64,
    twice: u64,
    /// The longest delay of a message, each its own (so they overtake one another).
    delay: u64,
    /// The devices detect the word within this.
    spread: u64,
    /// The longest wake check.
    check: u64,
    /// In 100 detections: the device is in a conversation; loses its link meanwhile; is
    /// restarted before it answered.
    busy: u64,
    unlinked: u64,
    restarted: u64,
    /// In 100 answers: the device cannot listen when its turn comes.
    unable: u64,
}

enum Ev {
    Do(In),
    Restart,
}

#[derive(Debug, Default, Clone)]
struct Device {
    /// It detected the word, is not busy, and its check holds.
    holds: bool,
    rank: Option<Rank>,
    restarted: bool,
    /// Listening now; and how many times it began to.
    answers: bool,
    began: u32,
    late: bool,
    /// Busy, and took the word for its conversation.
    takes: bool,
}

struct Sim {
    rng: Rng,
    house: House,
    t0: Instant,
    now: u64,
    events: BTreeMap<(u64, u64), (usize, Ev)>,
    seq: u64,
    nodes: Vec<Nearest>,
    next_id: u64,
}

#[derive(Debug, Default)]
struct Counts {
    words: u32,
    nobody: u32,
    one: u32,
    more: u32,
    late: u32,
    not_best: u32,
    gave_way: u32,
}

impl Sim {
    fn new(seed: u64, house: House) -> Sim {
        Sim {
            rng: Rng(seed),
            house,
            t0: Instant::now(),
            now: 0,
            events: BTreeMap::new(),
            seq: 0,
            nodes: Vec::new(),
            next_id: 1,
        }
    }

    fn plan(&mut self, at: u64, node: usize, ev: Ev) {
        self.seq += 1;
        self.events.insert((at, self.seq), (node, ev));
    }

    fn started(&mut self) -> Nearest {
        self.next_id += 1;
        // Ids in no order.
        let mut n = Nearest::new(
            self.next_id.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            "okay_alfred",
        );
        n.step(at(self.t0, self.now), In::Link(true), &mut Vec::new());
        n
    }

    /// One word, from a house at rest to a house at rest.
    fn word(&mut self) -> Vec<Device> {
        let h = self.house;
        let n = 1 + self.rng.to(4) as usize;
        self.now += 10_000;
        while self.nodes.len() < n {
            let d = self.started();
            self.nodes.push(d);
        }
        self.nodes.truncate(n);
        // They know of each other, mostly: a `here` may be lost too.
        for i in 0..n {
            let here = self.nodes[i].here(true, false);
            for j in 0..n {
                if j != i && !self.rng.percent(h.loss / 4) {
                    let t = at(self.t0, self.now);
                    self.nodes[j].step(t, In::Msg(here.clone()), &mut Vec::new());
                }
            }
        }
        let mut seen = vec![Device::default(); n];
        let start = self.now + 100;
        for (i, dev) in seen.iter_mut().enumerate() {
            if self.rng.percent(20) {
                continue; // Too far to hear it.
            }
            let t = start + self.rng.to(h.spread);
            let busy = self.rng.percent(h.busy);
            let checking = !busy && self.rng.percent(85);
            let kept = !checking || self.rng.percent(80);
            let d = Detected {
                bonus: if busy || self.rng.percent(10) {
                    BONUS
                } else {
                    0
                },
                busy,
                checking,
                // Few values: draws happen.
                ..heard(self.rng.to(60) as i16 * 10)
            };
            dev.holds = kept && !busy;
            dev.rank = Some(Rank(
                (d.score.db10 + d.bonus) as i32,
                Reverse(self.nodes[i].id),
            ));
            self.plan(t, i, Ev::Do(In::Detected(d)));
            if checking {
                let ms = 150 + self.rng.to(h.check - 150);
                self.plan(t + ms, i, Ev::Do(In::Checked { kept }));
            }
            if self.rng.percent(h.unlinked) {
                let down = t + self.rng.to(1500);
                self.plan(down, i, Ev::Do(In::Link(false)));
                let up = down + self.rng.to(1500);
                self.plan(up, i, Ev::Do(In::Link(true)));
            }
            if self.rng.percent(h.restarted) {
                let gone = t + self.rng.to(1500);
                self.plan(gone, i, Ev::Restart);
            }
        }
        while let Some(((ms, _), (i, ev))) = self.events.pop_first() {
            self.now = ms;
            match ev {
                Ev::Do(what) => self.step(i, what, &mut seen),
                Ev::Restart => {
                    // One that answers is not the network's fault: only before.
                    if !seen[i].answers && !seen[i].takes {
                        self.nodes[i] = self.started();
                        seen[i].holds = false;
                        seen[i].restarted = true;
                    }
                }
            }
        }
        seen
    }

    fn step(&mut self, i: usize, what: In, seen: &mut [Device]) {
        if seen[i].restarted && !matches!(what, In::Msg(_) | In::Link(_)) {
            return; // Of the program that is gone.
        }
        let mut out = Vec::new();
        self.nodes[i].step(at(self.t0, self.now), what, &mut out);
        for o in out {
            match o {
                Out::Send(m) => {
                    // Its own comes back too, as from Home Assistant's bus.
                    for j in 0..self.nodes.len() {
                        let copies = if self.rng.percent(self.house.loss) {
                            0
                        } else {
                            1 + self.rng.percent(self.house.twice) as u32
                        };
                        for _ in 0..copies {
                            let t = self.now + 1 + self.rng.to(self.house.delay - 1);
                            self.plan(t, j, Ev::Do(In::Msg(m.clone())));
                        }
                    }
                }
                Out::Answer { .. } if self.rng.percent(self.house.unable) => {
                    seen[i].holds = false;
                    self.step(i, In::Started(false), seen);
                }
                Out::Answer { late } => {
                    self.step(i, In::Started(true), seen);
                    (seen[i].answers, seen[i].late) = (true, late);
                    seen[i].began += 1;
                    if self.rng.percent(30) {
                        let t = self.now + self.rng.to(1500);
                        self.plan(t, i, Ev::Do(In::Cancelled));
                    }
                }
                Out::Quiet(Why::GaveWay) => seen[i].answers = false,
                Out::Quiet(Why::Busy) => seen[i].takes = true,
                Out::Quiet(_) => assert!(!seen[i].answers),
            }
        }
        if let Some(d) = self.nodes[i].deadline() {
            let ms = (d - self.t0).as_millis() as u64;
            self.plan(ms.max(self.now + 1), i, Ev::Do(In::Tick));
        }
    }
}

/// `words` words in such a house: the invariant asserted for each, and what happened.
fn many(seed: u64, house: House, words: u32) -> Counts {
    let mut sim = Sim::new(seed, house);
    let mut c = Counts::default();
    for w in 0..words {
        let seen = sim.word();
        let holding: Vec<&Device> = seen.iter().filter(|d| d.holds).collect();
        let answers = seen.iter().filter(|d| d.answers).count();
        let takes = seen.iter().any(|d| d.takes);
        assert!(
            seen.iter().all(|d| !d.answers || d.holds),
            "word {w}: {seen:?}"
        );
        c.gave_way += seen.iter().filter(|d| d.began > 0 && !d.answers).count() as u32;
        if holding.is_empty() {
            continue;
        }
        c.words += 1;
        c.late += seen.iter().any(|d| d.answers && d.late) as u32;
        match answers {
            0 if !takes => c.nobody += 1,
            0 => {}
            1 => c.one += 1,
            _ => c.more += 1,
        }
        assert!(answers > 0 || takes, "word {w}: nobody answers: {seen:?}");
        let best = holding.iter().map(|d| d.rank).max();
        c.not_best += !seen.iter().any(|d| d.answers && Some(d.rank) == best) as u32;
    }
    assert!(c.words > words / 2);
    c
}

const FINE: House = House {
    loss: 0,
    twice: 0,
    delay: 100,
    spread: 100,
    check: 900,
    busy: 0,
    unlinked: 0,
    restarted: 0,
    unable: 0,
};

#[test]
fn on_a_network_that_works_the_best_one_answers_alone() {
    let c = many(1, FINE, 10_000);
    assert_eq!((c.nobody, c.more, c.late), (0, 0, 0), "{c:?}");
    assert_eq!((c.not_best, c.gave_way), (0, 0), "{c:?}");
}

#[test]
fn somebody_always_answers_whatever_is_lost_late_or_reordered() {
    for (seed, loss) in [(2, 5), (3, 30), (4, 70), (5, 100)] {
        for delay in [100, 1000, 4000] {
            let house = House {
                loss,
                twice: 10,
                delay,
                spread: 900,
                check: 1800,
                ..FINE
            };
            let c = many(seed, house, 10_000);
            assert_eq!(c.nobody, 0);
        }
    }
}

#[test]
fn somebody_always_answers_with_links_down_and_restarts() {
    let house = House {
        loss: 20,
        twice: 10,
        delay: 2000,
        spread: 900,
        check: 1800,
        unlinked: 25,
        restarted: 15,
        ..FINE
    };
    assert_eq!(many(6, house, 20_000).nobody, 0);
}

/// A device that is the best and cannot listen (an announcement began on it) counts as one that
/// did not hear: another answers.
#[test]
fn somebody_always_answers_when_the_best_one_cannot() {
    let house = House {
        loss: 20,
        delay: 1000,
        spread: 500,
        unable: 30,
        ..FINE
    };
    assert_eq!(many(9, house, 20_000).nobody, 0);
}

/// A busy device that takes the word counts as an answer: the person is talking with it.
#[test]
fn somebody_always_answers_among_busy_devices() {
    let house = House {
        loss: 20,
        delay: 1000,
        spread: 500,
        busy: 30,
        ..FINE
    };
    assert_eq!(many(7, house, 20_000).nobody, 0);
}

/// The word said twice, and a network that stops for a while in between and then gives everything
/// it held, in order, as TCP does. The second time only one device hears it: it must answer,
/// whatever comes late of the first.
#[test]
fn what_comes_late_of_a_word_does_not_silence_the_next() {
    let mut rng = Rng(8);
    let mut bursts = 0;
    for w in 0..20_000 {
        let t0 = Instant::now();
        let mut d = [1, 2].map(|_| Nearest::new(rng.to(u64::MAX - 1), "okay_alfred"));
        for i in 0..2 {
            let here = d[1 - i].here(true, false);
            d[i].step(t0, In::Link(true), &mut Vec::new());
            d[i].step(t0, In::Msg(here), &mut Vec::new());
        }
        // Device 0 hears the first and answers; device 1 may hear it too.
        let stop = 1000 + rng.to(2000);
        let resume = stop + rng.to(6000);
        let again = 3500 + rng.to(4000);
        let mut events: BTreeMap<(u64, u64), (usize, In)> = BTreeMap::new();
        let first = 1000 + rng.to(100);
        let mut put = |ms, i: usize, what| {
            let n = events.len() as u64;
            events.insert((ms, n), (i, what));
        };
        let score = |r: &mut Rng| heard(r.to(60) as i16 * 10);
        put(first, 0, In::Detected(score(&mut rng)));
        put(first + 200 + rng.to(700), 0, In::Checked { kept: true });
        if rng.percent(50) {
            put(first + rng.to(100), 1, In::Detected(score(&mut rng)));
            put(
                first + 300 + rng.to(700),
                1,
                In::Checked {
                    kept: rng.percent(50),
                },
            );
        }
        put(again, 1, In::Detected(score(&mut rng)));
        put(again + 150 + rng.to(700), 1, In::Checked { kept: true });
        let mut seq = 100;
        let mut answered = false;
        let mut last = [0; 2];
        while let Some(((ms, _), (i, what))) = events.pop_first() {
            let mut out = Vec::new();
            d[i].step(at(t0, ms), what, &mut out);
            if matches!(out.last(), Some(Out::Answer { .. })) {
                d[i].step(at(t0, ms), In::Started(true), &mut out);
            }
            for o in out {
                match o {
                    Out::Send(m) => {
                        let mut t = ms + 5 + rng.to(40);
                        if (stop..resume).contains(&t) {
                            t = resume;
                            bursts += 1;
                        }
                        // In order.
                        last[i] = t.max(last[i]);
                        seq += 1;
                        events.insert((last[i], seq), (1 - i, In::Msg(m)));
                    }
                    Out::Answer { .. } if i == 1 => answered = ms >= again,
                    Out::Quiet(_) if i == 1 => answered = false,
                    _ => {}
                }
            }
            if let Some(at) = d[i].deadline() {
                seq += 1;
                let t = (at - t0).as_millis() as u64;
                events.insert((t.max(ms + 1), seq), (i, In::Tick));
            }
        }
        assert!(
            answered,
            "word {w}: stopped {stop}-{resume}, again at {again}"
        );
    }
    assert!(bursts > 10_000, "{bursts}");
}
