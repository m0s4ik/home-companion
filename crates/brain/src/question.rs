// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The Yes/No question before house commands that need a yes (covers, valves). The brain owns
//! it: the model asks once (`home_control`), then every answer, from the screen, a reflex, the
//! stop word or Home Assistant's transcript, goes through one door ([`Question::answer`]) and
//! the brain carries the command out itself. The model decides nothing after asking.
//!
//! A question is recognised by its actions ([`crate::house::key_of`]), not by an id the model
//! carries. A spoken yes waits a second before anything moves (a "no" or the stop word inside
//! that second wins); a yes on the screen is carried out at once. This module is the pure state
//! machine: time comes in, no Home Assistant, no threads.
//!
//! On a device that keeps to its room (`room_lock.set`) a command on anything else is a question
//! that needs the PIN ([`Needs::Pin`]): only the PIN, checked by the body on its screen, is a yes
//! to it ([`Via::Pin`]). A yes by voice or on the screen changes nothing; a no from anywhere
//! closes it.
//!
//! The same question comes before a command for a later time ([`Then::Schedule`]): the yes makes
//! it, nothing is asked when its time comes. Taking some away ([`Then::Cancel`]) always asks: the
//! model picks them and may pick the wrong one, the question says which they are, and to it
//! "cancel" is a yes. A new appointment ([`Then::Event`]) always asks too: nothing can take it
//! back from the user's calendar.

use crate::calendar::NewEvent;
use crate::house::Action;
use crate::later::{Later, Timing};

/// How long a question waits for an answer (ms).
pub const ASK_MS: i64 = 30_000;
/// The same for a question that needs the PIN: someone who knows it has to come and type it.
pub const PIN_MS: i64 = 60_000;
/// The same for a new appointment: its question is long, a day and an hour to check.
pub const EVENT_MS: i64 = 45_000;
/// How long a spoken yes waits before the command runs, so a "no" can still win (ms): two
/// seconds, a person needs about 1.4 s to see it and touch No (measured on the device).
pub const CONFIRM_DELAY_MS: i64 = 2_000;
/// How far back the clock may go under a question (ms): further, it was set to another time
/// (the device started with a wrong one) and the wait no longer means anything.
pub const CLOCK_STEP_MS: i64 = 5_000;

/// What the model is told when the question is on the screen.
pub const SAY_NOTHING: &str = "nothing: the device asks the question and hears the answer itself; \
     you will not see the answer and nothing is pending for you. Every later request, even the same \
     one, is a new call to home_control (or home_later, cancel_job, calendar_add)";

/// What a question takes for a yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// A yes, by voice or on the screen.
    Yes,
    /// The PIN of the room lock, typed on the screen and checked by the body.
    Pin,
}

impl Needs {
    /// `needs` on the wire (`confirm`, `home_control`'s `asked`): absent for a plain yes.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Needs::Yes => None,
            Needs::Pin => Some("pin"),
        }
    }
}

/// What the yes does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    /// The commands, now.
    Do,
    /// The commands at this time: an automation in Home Assistant (agent/planned.rs).
    Schedule(Timing),
    /// These commands for later are taken away, if they are still what the question said.
    Cancel(Vec<Later>),
    /// This appointment is written in its calendar, once.
    Event(NewEvent),
}

impl Then {
    /// Home Assistant takes its time after the yes: a command for later made or cancelled, an
    /// appointment written in a calendar that may be on the internet.
    pub fn takes_long(&self) -> bool {
        !matches!(self, Then::Do)
    }

    /// No other question may take its place in the same request, nor it another's: what it is
    /// about would be lost without a word.
    pub fn keeps_its_place(&self) -> bool {
        matches!(self, Then::Cancel(_) | Then::Event(_))
    }

    /// Whether to cancel something: its answers are not those of the other questions.
    pub fn cancels(&self) -> bool {
        matches!(self, Then::Cancel(_))
    }

    /// What a yes does can be put back from the screen: a command (not one that took the PIN), one
    /// for later (it is cancelled). Not an appointment, nor a cancellation.
    pub fn undoable(&self, needs: Needs) -> bool {
        match self {
            Then::Do => needs == Needs::Yes,
            Then::Schedule(_) => true,
            Then::Cancel(_) | Then::Event(_) => false,
        }
    }

    /// The same, give or take the few minutes of [`Timing::near`].
    pub fn near(&self, other: &Then) -> bool {
        match (self, other) {
            (Then::Schedule(a), Then::Schedule(b)) => a.near(b),
            _ => self == other,
        }
    }
}

/// Where an answer came from (or why the question closed without one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Screen,
    /// The right PIN, typed on the body's screen.
    Pin,
    VoiceReflex,
    VoiceHa,
    Stop,
    Timeout,
    Replaced,
}

impl Via {
    /// The name on the wire (`confirm.answer`, `confirm_done`).
    pub fn name(self) -> &'static str {
        match self {
            Via::Screen => "screen",
            Via::Pin => "pin",
            Via::VoiceReflex => "voice_reflex",
            Via::VoiceHa => "voice_ha",
            Via::Stop => "stop",
            Via::Timeout => "timeout",
            Via::Replaced => "replaced",
        }
    }

    /// A `via` the body may send. The brain's own reasons are not answers: voice_ha is built
    /// by `Brain::turn` from Home Assistant's transcript, timeout and replaced by the brain.
    pub fn parse(s: &str) -> Option<Via> {
        Some(match s {
            "screen" => Via::Screen,
            "pin" => Via::Pin,
            "voice_reflex" => Via::VoiceReflex,
            "stop" => Via::Stop,
            _ => return None,
        })
    }

    fn spoken(self) -> bool {
        matches!(self, Via::VoiceReflex | Via::VoiceHa)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Asked, nobody answered yet.
    Open,
    /// A spoken yes: it runs at `until_ms` unless a no comes first.
    Confirming {
        until_ms: i64,
        via: Via,
    },
    /// The yes is final; the commands run (or are about to).
    Executing {
        via: Via,
    },
    /// Done; `failed` = the full names of the devices that did not do it.
    Yes {
        via: Via,
        failed: Vec<String>,
    },
    No {
        via: Via,
    },
    /// Nobody answered in time, or another question took its place.
    Expired {
        via: Via,
    },
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Open => "open",
            State::Confirming { .. } => "confirming",
            State::Executing { .. } => "executing",
            State::Yes { .. } => "yes",
            State::No { .. } => "no",
            State::Expired { .. } => "expired",
        }
    }

    /// The state as `home_control` reports it to the model when its call matches this
    /// question: "waiting", "confirming", "done", "answered_no", "expired".
    pub fn reported(&self) -> &'static str {
        match self {
            State::Open => "waiting",
            State::Confirming { .. } => "confirming",
            State::Executing { .. } | State::Yes { .. } => "done",
            State::No { .. } => "answered_no",
            State::Expired { .. } => "expired",
        }
    }

    /// What the model is told to say then, when it matters.
    pub fn say(&self) -> Option<&'static str> {
        match self {
            State::Open | State::Confirming { .. } => Some(SAY_NOTHING),
            State::No { .. } => {
                Some("the user said no: nothing was done; say so in two words at most")
            }
            State::Expired { .. } => Some("the question expired: nothing was done"),
            _ => None,
        }
    }

    /// Still open for an answer.
    pub fn answerable(&self) -> bool {
        matches!(self, State::Open | State::Confirming { .. })
    }
}

/// What an answer changed (the brain turns it into events).
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Nothing: a late, repeated or meaningless answer.
    Ignored,
    /// A spoken yes: it runs at `until_ms` (`confirm_pending`).
    Pending { until_ms: i64 },
    /// A yes on the screen, or the PIN of a question that needs it: run it now.
    Execute,
    /// A no: closed (`confirm_done` with yes false).
    No,
}

#[derive(Debug, Clone)]
pub struct Question {
    pub id: i64,
    pub key: Vec<(String, String, String)>,
    pub actions: Vec<Action>,
    pub then: Then,
    pub text: String,
    /// The full name of each action's device; for [`Then::Cancel`] each command and when it runs.
    pub names: Vec<String>,
    pub asked_ms: i64,
    /// The brain's sequence number of the turn that asked (None: no turn was open).
    pub turn: Option<u64>,
    /// What it takes for a yes.
    pub needs: Needs,
    pub state: State,
    /// Carried out, and nobody knows whether it was done: Home Assistant did not answer (an
    /// appointment only).
    pub unsure: bool,
}

impl Question {
    pub fn new(
        id: i64,
        actions: Vec<Action>,
        text: String,
        asked_ms: i64,
        turn: Option<u64>,
        needs: Needs,
    ) -> Self {
        Question {
            id,
            key: crate::house::key_of(&actions),
            names: actions.iter().map(|a| a.entity.full_name()).collect(),
            actions,
            then: Then::Do,
            text,
            asked_ms,
            turn,
            needs,
            state: State::Open,
            unsure: false,
        }
    }

    /// The same question, about something else than doing its commands now.
    pub fn then(mut self, then: Then) -> Self {
        self.then = then;
        self
    }

    /// How long the question waits for its answer (ms).
    fn wait_ms(&self) -> i64 {
        match (self.needs, &self.then) {
            (Needs::Pin, _) => PIN_MS,
            (Needs::Yes, Then::Event(_)) => EVENT_MS,
            (Needs::Yes, _) => ASK_MS,
        }
    }

    /// When the question closes unanswered (unix s), as the screen shows it.
    pub fn expires_at(&self) -> i64 {
        (self.asked_ms + self.wait_ms()) / 1000
    }

    /// The one door for answers. Open: a no closes, a yes on the screen runs at once, a spoken
    /// yes waits [`CONFIRM_DELAY_MS`]. Confirming: a no still wins, a yes on the screen runs at
    /// once, another spoken yes changes nothing. Anything else: ignored. With [`Needs::Pin`] the
    /// only yes is the PIN's, carried out at once; the PIN answers no other question.
    pub fn answer(&mut self, yes: bool, via: Via, now_ms: i64) -> Effect {
        if yes && (self.needs == Needs::Pin) != (via == Via::Pin) {
            return Effect::Ignored;
        }
        match (&self.state, yes) {
            (State::Open | State::Confirming { .. }, false) => {
                self.state = State::No { via };
                Effect::No
            }
            (State::Open | State::Confirming { .. }, true)
                if matches!(via, Via::Screen | Via::Pin) =>
            {
                self.state = State::Executing { via };
                Effect::Execute
            }
            (State::Open, true) if via.spoken() => {
                let until_ms = now_ms + CONFIRM_DELAY_MS;
                self.state = State::Confirming { until_ms, via };
                Effect::Pending { until_ms }
            }
            _ => Effect::Ignored,
        }
    }

    /// It was answered with the PIN it needed: its commands may reach outside the room.
    pub fn unlocked(&self) -> bool {
        self.needs == Needs::Pin
            && matches!(
                self.state,
                State::Executing { via: Via::Pin } | State::Yes { via: Via::Pin, .. }
            )
    }

    /// Unanswered for too long: closed. So is one whose clock was set back ([`CLOCK_STEP_MS`]),
    /// open or waiting out a spoken yes: it would last until the clock is there again.
    pub fn expired(&self, now_ms: i64) -> bool {
        match self.state {
            State::Open => !(-CLOCK_STEP_MS..=self.wait_ms()).contains(&(now_ms - self.asked_ms)),
            State::Confirming { until_ms, .. } => {
                now_ms < until_ms - CONFIRM_DELAY_MS - CLOCK_STEP_MS
            }
            _ => false,
        }
    }

    /// A spoken yes whose second has passed: it becomes final.
    pub fn confirm_due(&mut self, now_ms: i64) -> bool {
        if let State::Confirming { until_ms, via } = self.state
            && now_ms >= until_ms
        {
            self.state = State::Executing { via };
            return true;
        }
        false
    }

    /// The next moment this question needs the clock (ms).
    pub fn deadline(&self) -> Option<i64> {
        match self.state {
            State::Open => Some(self.asked_ms + self.wait_ms() + 1),
            State::Confirming { until_ms, .. } => Some(until_ms),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q() -> Question {
        Question::new(
            1,
            Vec::new(),
            "Chiudo X?".into(),
            1_000,
            Some(3),
            Needs::Yes,
        )
    }

    fn pin() -> Question {
        Question {
            needs: Needs::Pin,
            ..q()
        }
    }

    #[test]
    fn only_the_pin_answers_a_question_that_needs_it() {
        for via in [
            Via::Screen,
            Via::VoiceReflex,
            Via::VoiceHa,
            Via::Stop,
            Via::Timeout,
            Via::Replaced,
        ] {
            let mut a = pin();
            assert_eq!(a.answer(true, via, 2_000), Effect::Ignored, "{via:?}");
            assert_eq!(a.state, State::Open, "{via:?}");
            assert!(!a.confirm_due(60_000) && !a.unlocked(), "{via:?}");
            // Still open for the PIN.
            assert_eq!(a.answer(true, Via::Pin, 3_000), Effect::Execute);
            assert_eq!(a.state, State::Executing { via: Via::Pin });
            assert!(a.unlocked());
            assert_eq!(a.answer(true, Via::Pin, 3_001), Effect::Ignored);
        }
        // A no closes it, from anywhere, and the PIN comes too late.
        for via in [
            Via::Screen,
            Via::Pin,
            Via::VoiceReflex,
            Via::VoiceHa,
            Via::Stop,
        ] {
            let mut a = pin();
            assert_eq!(a.answer(false, via, 2_000), Effect::No, "{via:?}");
            assert_eq!(a.answer(true, Via::Pin, 2_001), Effect::Ignored);
            assert!(!a.unlocked());
        }
        // The PIN is no yes to a plain question, and a plain yes unlocks nothing.
        let mut b = q();
        assert_eq!(b.answer(true, Via::Pin, 2_000), Effect::Ignored);
        assert_eq!(b.answer(true, Via::Screen, 2_000), Effect::Execute);
        assert!(!b.unlocked());
    }

    #[test]
    fn a_question_with_the_pin_waits_a_minute() {
        let a = pin();
        assert_eq!(a.expires_at(), 61);
        assert!(!a.expired(61_000));
        assert!(a.expired(61_001));
        assert_eq!(a.deadline(), Some(61_001));
    }

    /// The device starts with a wrong time and gets the right one while a question is open.
    #[test]
    fn a_clock_set_back_keeps_no_question_alive() {
        const HOUR: i64 = 3_600_000;
        let ask = |needs| Question {
            asked_ms: 2 * HOUR,
            needs,
            ..q()
        };
        for needs in [Needs::Yes, Needs::Pin] {
            let a = ask(needs);
            assert!(a.expired(HOUR), "{needs:?}");
            // A small correction, or a time read just before the question was asked, is not that.
            assert!(!a.expired(2 * HOUR - 1), "{needs:?}");
            assert!(!a.expired(2 * HOUR - CLOCK_STEP_MS), "{needs:?}");
            assert!(a.expired(2 * HOUR - CLOCK_STEP_MS - 1), "{needs:?}");
        }
        // Nor a spoken yes, which would move the blind an hour later.
        let mut b = ask(Needs::Yes);
        b.answer(true, Via::VoiceReflex, 2 * HOUR);
        assert!(!b.expired(2 * HOUR));
        assert!(!b.expired(2 * HOUR + HOUR), "late: it is due, not expired");
        assert!(b.expired(HOUR));
    }

    #[test]
    fn a_spoken_yes_waits_and_a_no_wins() {
        let mut a = q();
        assert_eq!(
            a.answer(true, Via::VoiceReflex, 2_000),
            Effect::Pending {
                until_ms: 2_000 + CONFIRM_DELAY_MS
            }
        );
        assert_eq!(a.answer(true, Via::VoiceHa, 2_100), Effect::Ignored);
        assert_eq!(a.deadline(), Some(2_000 + CONFIRM_DELAY_MS));
        assert!(!a.confirm_due(2_000 + CONFIRM_DELAY_MS - 1));
        assert_eq!(a.answer(false, Via::Stop, 2_500), Effect::No);
        assert_eq!(a.state, State::No { via: Via::Stop });
        assert!(!a.confirm_due(5_000));
        let mut b = q();
        b.answer(true, Via::VoiceHa, 2_000);
        assert!(b.confirm_due(2_000 + CONFIRM_DELAY_MS));
        assert_eq!(b.state, State::Executing { via: Via::VoiceHa });
        assert_eq!(
            b.answer(false, Via::Screen, 2_001 + CONFIRM_DELAY_MS),
            Effect::Ignored
        );
    }

    #[test]
    fn a_screen_yes_runs_at_once_also_inside_the_second() {
        let mut a = q();
        assert_eq!(a.answer(true, Via::Screen, 2_000), Effect::Execute);
        assert_eq!(a.answer(true, Via::Screen, 2_001), Effect::Ignored);
        let mut b = q();
        b.answer(true, Via::VoiceReflex, 2_000);
        assert_eq!(b.answer(true, Via::Screen, 2_500), Effect::Execute);
        assert_eq!(b.state, State::Executing { via: Via::Screen });
    }

    #[test]
    fn unanswered_questions_expire_after_thirty_seconds() {
        let a = q();
        assert_eq!(a.expires_at(), 31);
        assert!(!a.expired(31_000));
        assert!(a.expired(31_001));
        assert_eq!(a.deadline(), Some(31_001));
    }

    #[test]
    fn only_the_body_answers_names() {
        for v in [Via::Screen, Via::Pin, Via::VoiceReflex, Via::Stop] {
            assert_eq!(Via::parse(v.name()), Some(v));
        }
        assert_eq!(Via::parse("voice_ha"), None);
        assert_eq!(Via::parse("timeout"), None);
        assert_eq!(Via::parse("replaced"), None);
        // A yes "by the stop word" means nothing.
        assert_eq!(q().answer(true, Via::Stop, 2_000), Effect::Ignored);
    }
}
