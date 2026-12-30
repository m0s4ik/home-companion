// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The server's clock seen from here: when, on the local clock, a moment of the server's is.
//!
//! [`TimeFilter`] is the two-state Kalman filter of the specification (`messaging.md`, "Time
//! filter": offset and drift), with its constants; [`ClockSync`] asks the server for the time in
//! bursts and gives the filter only the best answer of each ("Clock synchronization").
//!
//! All times are microseconds. The local clock must be one that nobody corrects
//! (`CLOCK_MONOTONIC_RAW`): the filter finds the drift between the two quartzes by itself, and a clock
//! that NTP speeds up and slows down is not a quartz.

/// Multiple of the worst error above which a measurement surprises.
const ADAPTIVE_CUTOFF: f64 = 3.0;
/// Measurements before a surprise makes the filter forget.
const MIN_SAMPLES: u32 = 100;
/// How much it forgets (the square of the factor 2).
const FORGET: f64 = 4.0;
/// Drift random walk, squared.
const DRIFT_PROCESS: f64 = 1e-11 * 1e-11;
/// The drift is used once it is this many times its own uncertainty (squared).
const DRIFT_SIGNIFICANCE: f64 = 4.0;
const MAX_ERROR_SCALE: f64 = 0.5;

/// Offset (the server's clock minus ours) and drift, with their uncertainties.
#[derive(Debug, Clone)]
pub struct TimeFilter {
    offset: f64,
    drift: f64,
    var_offset: f64,
    covariance: f64,
    var_drift: f64,
    last_update: i64,
    count: u32,
    use_drift: bool,
}

impl Default for TimeFilter {
    fn default() -> TimeFilter {
        TimeFilter {
            offset: 0.0,
            drift: 0.0,
            var_offset: f64::INFINITY,
            covariance: 0.0,
            var_drift: 0.0,
            last_update: 0,
            count: 0,
            use_drift: false,
        }
    }
}

impl TimeFilter {
    /// One measurement: the offset, the most it can be wrong, when (local time). False = discarded.
    pub fn update(&mut self, measurement: i64, max_error: i64, at: i64) -> bool {
        if max_error <= 0 || (at <= self.last_update && self.count > 0) {
            return false;
        }
        let (z, max_error) = (measurement as f64, max_error as f64);
        let dt = (at as f64) - (self.last_update as f64);
        self.last_update = at;
        let r = (MAX_ERROR_SCALE * max_error).powi(2);
        if self.count < 2 {
            if self.count == 1 {
                self.drift = (z - self.offset) / dt;
                self.var_drift = (self.var_offset + r) / (dt * dt);
            }
            self.offset = z;
            self.var_offset = r;
            self.count += 1;
            return true;
        }

        let predicted = self.offset + self.drift * dt;
        let mut vo = self.var_offset + 2.0 * self.covariance * dt + self.var_drift * dt * dt;
        let mut co = self.covariance + self.var_drift * dt;
        let mut vd = self.var_drift + DRIFT_PROCESS * dt;
        let surprise = z - predicted;
        if self.count < MIN_SAMPLES {
            self.count += 1;
        } else if surprise.abs() > ADAPTIVE_CUTOFF * max_error {
            vo *= FORGET;
            co *= FORGET;
            vd *= FORGET;
        }
        let s = vo + r;
        let (gain_offset, gain_drift) = (vo / s, co / s);
        self.offset = predicted + gain_offset * surprise;
        self.drift += gain_drift * surprise;
        self.var_drift = vd - gain_drift * co;
        self.covariance = co - gain_drift * vo;
        self.var_offset = vo - gain_offset * vo;
        self.use_drift = self.drift * self.drift > DRIFT_SIGNIFICANCE * self.var_drift;
        true
    }

    fn slope(&self) -> f64 {
        if self.use_drift { self.drift } else { 0.0 }
    }

    /// The server's time at a local one.
    pub fn server_time(&self, local: i64) -> i64 {
        let since = local as f64 - self.last_update as f64;
        local.saturating_add((self.offset + self.slope() * since).round() as i64)
    }

    /// The local time at one of the server's.
    pub fn local_time(&self, server: i64) -> i64 {
        // (server - offset + d*last) / (1 + d), written around `last_update` so that the numbers
        // stay small and no microsecond is lost to the size of a clock that runs for months.
        let since = (server as f64 - self.last_update as f64 - self.offset) / (1.0 + self.slope());
        self.last_update.saturating_add(since.round() as i64)
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    /// The standard deviation of the offset, in microseconds.
    pub fn error_us(&self) -> f64 {
        self.var_offset.sqrt()
    }
}

/// Messages in a burst: only one with all its answers counts.
const BURST: u32 = 8;
/// How long an answer may take.
const REPLY_TIMEOUT: i64 = 1_000_000;
/// From the start of a burst to the next, while the clock is not known yet and then. The
/// specification wants at most ten seconds.
const PERIOD_FIRST: i64 = 500_000;
const PERIOD: i64 = 8_000_000;
/// Bursts before the longer period: about eight seconds of them, which on a slow Wi-Fi halve the
/// error that is left.
const FIRST_BURSTS: u32 = 16;
/// Asks the time and keeps the filter.
#[derive(Debug, Clone, Default)]
pub struct ClockSync {
    filter: TimeFilter,
    /// The `client/time` without an answer yet.
    waiting: Option<i64>,
    /// Answers in this burst; 0 with nothing waiting = between two bursts.
    answers: u32,
    /// The best measurement of the burst: worst error, offset, when.
    best: Option<(i64, i64, i64)>,
    next_burst: i64,
    /// When the filter last took something.
    last_good: Option<i64>,
}

fn clamp(v: i128) -> i64 {
    v.clamp(i64::MIN.into(), i64::MAX.into()) as i64
}

impl ClockSync {
    pub fn filter(&self) -> &TimeFilter {
        &self.filter
    }

    /// Whether times can be converted, so that the server may send audio: after one good burst, as the
    /// specification says. Waiting for a small error would leave the player out for half a minute on
    /// an ordinary Wi-Fi; what is left of it goes away while it plays, by a few frames at a time.
    pub fn is_ready(&self) -> bool {
        self.filter.count() >= 1
    }

    /// When the last good burst ended.
    pub fn last_good(&self) -> Option<i64> {
        self.last_good
    }

    /// Whether to send a `client/time` now, with this time in it.
    pub fn poll(&mut self, now: i64) -> Option<i64> {
        if let Some(sent) = self.waiting {
            if now.saturating_sub(sent) < REPLY_TIMEOUT {
                return None;
            }
            self.end_burst();
        }
        if self.answers == 0 {
            if now < self.next_burst {
                return None;
            }
            let period = if self.filter.count() < FIRST_BURSTS {
                PERIOD_FIRST
            } else {
                PERIOD
            };
            self.next_burst = now.saturating_add(period);
        }
        self.waiting = Some(now);
        Some(now)
    }

    /// When to call [`ClockSync::poll`] again if no answer comes.
    pub fn next_poll(&self) -> i64 {
        match self.waiting {
            Some(sent) => sent.saturating_add(REPLY_TIMEOUT),
            None if self.answers > 0 => i64::MIN,
            None => self.next_burst,
        }
    }

    fn end_burst(&mut self) {
        self.waiting = None;
        self.answers = 0;
        self.best = None;
    }

    /// Nothing may be sent for a while (new keys): the burst is lost.
    pub fn interrupt(&mut self) {
        self.end_burst();
    }

    /// A `server/time`: what we sent, when the server had it, when it answered, when the answer was
    /// here. True if the filter took a new measurement.
    pub fn answer(&mut self, sent: i64, received: i64, answered: i64, now: i64) -> bool {
        // An answer that came after its burst was given up, or that nobody asked for.
        if self.waiting != Some(sent) {
            return false;
        }
        self.waiting = None;
        // Any number may come from outside: the sums need more than 64 bits.
        let [t1, t2, t3, t4] = [sent, received, answered, now].map(i128::from);
        let offset = clamp(((t2 - t1) + (t3 - t4)) / 2);
        let max_error = clamp(((t4 - t1) - (t3 - t2)) / 2);
        if max_error > 0 && self.best.is_none_or(|(e, ..)| max_error < e) {
            self.best = Some((max_error, offset, now));
        }
        self.answers += 1;
        if self.answers < BURST {
            return false;
        }
        let best = self.best;
        self.end_burst();
        let fed = best.is_some_and(|(e, offset, at)| self.filter.update(offset, e, at));
        if fed {
            self.last_good = Some(now);
        }
        fed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server whose clock is ahead by `offset` and faster by `ppm`, over a network with delays that
    /// change at every message.
    struct World {
        offset: f64,
        ppm: f64,
        now: i64,
        seed: u64,
        /// The shortest delay of a message and how much longer it may be, in microseconds.
        delays: (i64, u64),
    }

    impl World {
        fn new(offset: f64, ppm: f64) -> World {
            World {
                offset,
                ppm,
                now: 1_000_000,
                seed: 7,
                delays: (500, 4000),
            }
        }

        fn server(&self, local: i64) -> i64 {
            (local as f64 * (1.0 + self.ppm * 1e-6) + self.offset).round() as i64
        }

        fn delay(&mut self) -> i64 {
            self.seed = self
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            self.delays.0 + ((self.seed >> 33) % self.delays.1) as i64
        }

        /// Runs the synchronization for a while; how many measurements the filter took.
        fn run(&mut self, sync: &mut ClockSync, micros: i64) -> usize {
            let end = self.now + micros;
            let mut fed = 0;
            while self.now < end {
                match sync.poll(self.now) {
                    Some(sent) => {
                        let there = self.now + self.delay();
                        let back = there + 80;
                        self.now = back + self.delay();
                        fed += usize::from(sync.answer(
                            sent,
                            self.server(there),
                            self.server(back),
                            self.now,
                        ));
                    }
                    None => self.now = sync.next_poll().max(self.now + 1),
                }
            }
            fed
        }

        fn error(&self, sync: &ClockSync, ahead: i64) -> i64 {
            let local = self.now + ahead;
            (sync.filter().local_time(self.server(local)) - local).abs()
        }
    }

    #[test]
    fn it_is_ready_in_a_second_and_right_within_a_millisecond() {
        for offset in [-9e12, -5e3, 0.0, 3e9, 4e15] {
            let mut w = World::new(offset, 0.0);
            let mut sync = ClockSync::default();
            assert!(!sync.is_ready());
            w.run(&mut sync, 1_000_000);
            assert!(sync.is_ready(), "{offset}");
            w.run(&mut sync, 60_000_000);
            assert!(w.error(&sync, 0) < 1000, "{offset}: {}", w.error(&sync, 0));
        }
    }

    #[test]
    fn on_a_slow_wifi_it_is_ready_in_seconds_and_gets_better() {
        // The shortest delay each way and how much longer it may be; then the limits: until ready, and
        // the error then and half a minute later, a second ahead. In milliseconds.
        for (delays, ready, first, later) in [
            ((500, 4_000), 100, 2, 2),
            ((10_000, 10_000), 500, 5, 3),
            ((20_000, 20_000), 1_000, 10, 5),
            ((50_000, 50_000), 2_000, 25, 12),
        ] {
            for seed in 0..50 {
                let mut w = World::new(5e8, 50.0);
                (w.seed, w.delays) = (seed * 7919 + 1, delays);
                let mut sync = ClockSync::default();
                while !sync.is_ready() {
                    w.run(&mut sync, 1);
                }
                let what = format!("{delays:?}, {seed}");
                assert!(w.now - 1_000_000 < ready * 1000, "{what}: {}", w.now);
                let error = w.error(&sync, 1_000_000);
                assert!(error < first * 1000, "{what}: {error} at first");
                w.run(&mut sync, 30_000_000);
                let error = w.error(&sync, 1_000_000);
                assert!(error < later * 1000, "{what}: {error} later");
            }
        }
    }

    #[test]
    fn it_follows_two_quartzes_that_do_not_agree() {
        for ppm in [-100.0, -20.0, 20.0, 100.0] {
            let mut w = World::new(5e8, ppm);
            let mut sync = ClockSync::default();
            w.run(&mut sync, 600_000_000);
            assert!(sync.filter().use_drift, "{ppm}");
            // Also five seconds ahead, as far as the audio in the buffer goes.
            assert!(
                w.error(&sync, 5_000_000) < 1000,
                "{ppm}: {}",
                w.error(&sync, 5_000_000)
            );
        }
    }

    #[test]
    fn it_comes_back_after_the_servers_clock_jumped() {
        let mut w = World::new(5e8, 0.0);
        let mut sync = ClockSync::default();
        // Long enough for the filter to be allowed to forget.
        w.run(&mut sync, 1_000_000_000);
        assert_eq!(sync.filter().count(), MIN_SAMPLES);
        w.offset += 50_000.0;
        w.run(&mut sync, 300_000_000);
        assert!(w.error(&sync, 0) < 1000, "{}", w.error(&sync, 0));
    }

    #[test]
    fn both_conversions_are_one_the_inverse_of_the_other() {
        let mut w = World::new(-7e11, 60.0);
        let mut sync = ClockSync::default();
        w.run(&mut sync, 300_000_000);
        for ahead in [-3_000_000, 0, 1, 777, 5_000_000] {
            let local = w.now + ahead;
            let back = sync.filter().local_time(sync.filter().server_time(local));
            assert!((back - local).abs() <= 1, "{ahead}");
        }
    }

    #[test]
    fn the_filter_does_what_the_specification_writes() {
        let mut f = TimeFilter::default();
        // No error, or a negative one: not a measurement.
        assert!(!f.update(5, 0, 100));
        assert!(!f.update(5, -3, 100));
        assert!(f.update(1000, 200, 1_000_000));
        assert_eq!((f.offset, f.var_offset, f.count), (1000.0, 1e4, 1));
        // Not later than the one before.
        assert!(!f.update(1000, 200, 1_000_000));
        assert!(f.update(1100, 200, 2_000_000));
        assert_eq!((f.offset, f.drift, f.count), (1100.0, 1e-4, 2));
        assert_eq!(f.var_drift, 2e4 / 1e12);
        // The third by hand: predicted 1200; variance 1e4 + 2e4 = 3e4 against 1e4 of the measurement.
        assert!(f.update(1240, 200, 3_000_000));
        assert!((f.offset - 1230.0).abs() < 1e-6, "{}", f.offset);
        assert!((f.var_offset - 7500.0).abs() < 1e-3, "{}", f.var_offset);
        assert!((f.drift - 1.2e-4).abs() < 1e-9, "{}", f.drift);
    }

    #[test]
    fn a_burst_with_an_answer_missing_does_not_count() {
        let mut sync = ClockSync::default();
        let mut now = 10_000_000;
        for _ in 0..BURST - 1 {
            let sent = sync.poll(now).unwrap();
            // Only one question at a time.
            assert_eq!(sync.poll(now + 10), None);
            now += 1000;
            assert!(!sync.answer(sent, 500, 501, now));
        }
        let lost = sync.poll(now).unwrap();
        assert_eq!(sync.next_poll(), lost + REPLY_TIMEOUT);
        now += REPLY_TIMEOUT;
        // The next burst starts, and the late answer is not one of its own.
        let first = sync.poll(now).unwrap();
        assert!(!sync.answer(lost, 500, 501, now + 5));
        assert_eq!(sync.waiting, Some(first));
        assert_eq!((sync.filter().count(), sync.last_good()), (0, None));
        // An answer to what was never asked.
        assert!(!sync.answer(12, 500, 501, now + 5));
    }

    #[test]
    fn bursts_start_less_than_ten_seconds_apart() {
        let mut w = World::new(0.0, 0.0);
        let mut sync = ClockSync::default();
        let fed = w.run(&mut sync, 100_000_000);
        assert!((24..=30).contains(&fed), "{fed}");
        // And a server that never answers gets one question a period, not a stream of them.
        let mut asked = 0;
        for ms in 0..60_000 {
            asked += i32::from(sync.poll(w.now + ms * 1000).is_some());
        }
        assert!((6..=9).contains(&asked), "{asked}");
    }

    #[test]
    fn any_number_from_the_server_is_survived() {
        let extremes = [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX];
        let mut sync = ClockSync::default();
        let mut now = 1;
        for a in extremes {
            for b in extremes {
                for _ in 0..BURST {
                    now += 2_000_000;
                    if let Some(sent) = sync.poll(now) {
                        sync.answer(sent, a, b, now + 3);
                    }
                }
                for t in extremes {
                    sync.filter().local_time(t);
                    sync.filter().server_time(t);
                }
            }
        }
        assert!(sync.filter().count() > 0);
    }
}
