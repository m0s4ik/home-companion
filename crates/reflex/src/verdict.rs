// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The gate's verdict on an utterance held back for the reflexes.
//!
//! # Objective (written before any measurement)
//!
//! On the labelled recordings of the reflex bench:
//!
//! 1. **Zero false accepts**: no negative (an utterance that was for Home Assistant) is acted on
//!    as a reflex.
//! 2. **Fewer than 5 % of the true reflexes rejected** (released to Home Assistant, by a partial
//!    or by the final rule).
//!
//! A rule that fails (1) is out whatever its (2). Among the rules that meet both, the one that
//! releases negatives earliest wins; ties go to the simpler rule.
//!
//! The acceptance rules compared:
//!
//! - **A** (today, [`crate::Grammar::decide_covered`]): the whole text is one phrase, no `[unk]`,
//!   every confidence at least the threshold, and the speech detector's speech covered by the
//!   words at both ends.
//! - **B** (Vosk only): the same without the detector's coverage; the drop of leading words
//!   inside the wake tail is kept.
//! - **C(S)** (B + tail coverage): speech the detector heard after the last word, up to the
//!   moment of the decision, longer than `S` rejects; `S` in [`TAIL_SLACKS_S`].
//!
//! The early release compared with them: a partial that, after the wake tail, contains `[unk]` or
//! is not a word-prefix of any phrase of the grammar releases the utterance live, once it has
//! stayed so for `K` ([`STABILITY_MS`]).

//!
//! # The verdict
//!
//! [`verdict`] decides everything the body's gate decides, from events, with no I/O and no clock
//! of its own (the body passes the elapsed time and its [`Vad`] in [`Ctx`]). "Over" below = the
//! detector heard the end of speech or nobody speaking ([`Vad::ended`], [`Vad::nobody_spoke`]);
//! every event notices it, `SpeechEnd` only says so explicitly. After any verdict but `Hold` and
//! `Flush` the utterance is decided and later events give `Hold`.
//!
//! | Event | Condition | Verdict |
//! |---|---|---|
//! | `Partial` | before [`WAKE_TAIL_S`] of audio, or no sound heard after it | `Hold` |
//! | `Partial` | the beginning of a phrase, after up to [`PARTIAL_LEAD_WORDS`] leading words, no `[unk]` ([`fits`]) | `Hold` (the stability clock stops) |
//! | `Partial` | anything else, for `stability_s` already (0: at once) | `Release { live: true }` |
//! | `Final` | rule A, Vosk's endpoint, not over | `Hold` (kept for the end of speech) |
//! | `Final` (or the kept one when over) | accepted by the rule, not `Yes` | `Act(c)` |
//! | | accepted, `Yes`, no question open | `Release { live: !over }` |
//! | | empty, not over | `Hold` (the helper goes on) |
//! | | empty, over, less speech than [`Vad::MIN_SPEECH_MS`] | `Quiet` |
//! | | empty, over, a question asked ([`Ctx::asked`]) | `Hold` (the helper goes on) |
//! | | empty, over, before `no_words_wait_s` | `Hold` (the helper goes on: no restart) |
//! | | empty, over, later | `Release { live: true }` |
//! | | rejected, ends on an open word ([`unfinished`]) | `Release { live: true }` |
//! | | rejected otherwise (not one phrase, `[unk]`, unsure, speech outside the words) | `Release { live: !over }` |
//! | any | over (first time since speech), no result yet, no `E` pending | `Flush`: the body sends `E` |
//! | any | `E` sent `helper_wait_s` ago, no result | `Release { live: false }`; a question asked and no words yet: as an empty result, until a late one comes |
//! | any | the partial has been offending for `stability_s` | `Release { live: true }` |
//! | any | a question asked, sound without words that may be an answer ([`may_answer`]), `asked_silence_s` of silence | `Release { live: false }` |
//! | any | after sound without words, `no_words_silence_s` of silence | `Quiet` |
//! | any | `max_listen_s` reached (a question asked: since the last sound without words), no `E` pending | `Release { live: true }`; a question asked and no words yet: `Quiet` |
//! | `HelperLost` | | `Release { live: no E pending }` |
//! | otherwise | | `Hold` |
//!
//! With a question asked, a sound without words is over and done with: the words said after it are
//! judged on their own (rule A's coverage starts from the last sound), so "sì", "no" or "basta"
//! after a cough are the reflexes they would have been without it.

/// (1): negatives acted on, allowed.
pub const OBJECTIVE_MAX_FALSE_ACCEPTS: usize = 0;
/// (2): true reflexes rejected, strictly below this share.
pub const OBJECTIVE_MAX_REJECTED_SHARE: f32 = 0.05;
/// The tail slacks of rule C swept by the bench, in seconds.
pub const TAIL_SLACKS_S: [f32; 4] = [0.6, 0.8, 1.0, 1.5];
/// The partial stabilities of the early release swept by the bench, in milliseconds.
pub const STABILITY_MS: [u32; 3] = [0, 200, 400];

use crate::grammar::{Command, Decision, Grammar, Word};
use crate::vad::{FRAME, FRAME_MS, Vad, WAKE_TAIL_S};

/// What the body does with the utterance now.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Keep buffering and feeding the helper.
    Hold,
    /// Keep buffering and feeding the helper, and send it `E` now (once): the detector heard the
    /// end of speech and the helper has not answered yet.
    Flush,
    /// Not a reflex: Home Assistant gets the utterance. `live`: the user may still be speaking:
    /// send the buffer and keep streaming; false: the speech is over: buffer, then audio-stop.
    Release { live: bool },
    /// A reflex: the body does it.
    Act(Command),
    /// Nobody spoke: the conversation ends quietly (neither a reflex nor for Home Assistant).
    Quiet,
}

/// The acceptance rule of a final result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    /// A: [`Grammar::decide_covered`]; the decision waits for the detector's end of speech.
    Covered,
    /// B: Vosk only; decided as soon as Vosk's result comes.
    VoskOnly,
    /// C: B, and no more than `slack_s` of speech after the last word, up to the decision.
    TailCovered { slack_s: f32 },
}

/// What happens to the utterance, as the body reports it.
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// The helper's partial result changed (`audio_s`: audio of the utterance it had decoded).
    Partial {
        text: &'a str,
        audio_s: f32,
    },
    /// The detector heard the end of speech or nobody speaking. The body may send it once or on
    /// every frame while it lasts; every other event notices it too.
    SpeechEnd,
    /// The helper's result: at Vosk's own end of speech (`endpoint`) or after `E`.
    Final {
        text: &'a str,
        words: &'a [Word],
        endpoint: bool,
    },
    /// Time passing (every microphone frame).
    Tick,
    HelperLost,
}

/// The gate's limits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Still speaking after this long: Home Assistant takes it live.
    pub max_listen_s: f32,
    /// After `E`, how long the helper may take.
    pub helper_wait_s: f32,
    /// Sound without words before this: keep listening (a breath, a pause after the wake word).
    pub no_words_wait_s: f32,
    /// After sound without words, this much silence: nobody is going to speak.
    pub no_words_silence_s: f32,
    /// The same when a question was asked and the sound may be its answer: then Home Assistant
    /// gets it. Long enough for who coughs, or hears the cue out, and then answers (noise to
    /// 1.3 s or the cue's echo to 1.0 s and "sì" at 3.2 s: pauses of 1.9 and 2.2 s), with 0.8 s to
    /// spare; no longer, because the "sì" that was the sound itself waits all of it.
    pub asked_silence_s: f32,
    /// The early release: how long a partial that cannot become a phrase must stay so (None: no
    /// early release).
    pub stability_s: Option<f32>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_listen_s: 8.0,
            helper_wait_s: 1.5,
            no_words_wait_s: 3.0,
            no_words_silence_s: Vad::NO_SPEECH_MS as f32 / 1000.0,
            asked_silence_s: 3.0,
            stability_s: Some(DEFAULT_STABILITY_S),
        }
    }
}

/// The early release's stability: the bench's winner. 29 labelled utterances (16 true reflexes,
/// 13 negatives), rule A: K = 0 / 200 / 400 ms released the negatives at a median 1.36 / 1.58 /
/// 1.78 s of audio (3.42 s without the early release) and rejected 1 / 1 / 0 true reflexes that
/// the final rule accepts (Vosk's first partial, ~1.1 s into the audio, can hold a wake-tail
/// word that the next one, 0.24 s later, has dropped: K must outlast one partial step).
pub const DEFAULT_STABILITY_S: f32 = 0.4;
/// The acceptance rule: the bench's winner. Every configuration rejected at least 5 of the 16
/// true reflexes (5 under every rule; A: 7, B and C with S >= 1.0 s: 5), so none met the
/// objective and A stays. Without the early release, or with K = 400 ms, B and every C acted on
/// 1 of the 13 negatives (0 with K = 0 or 200 ms); the "hard" class had 2 examples, too few to
/// drop the coverage.
pub const DEFAULT_RULE: Rule = Rule::Covered;

impl Default for Rule {
    fn default() -> Self {
        DEFAULT_RULE
    }
}

/// What the verdict reads, owned by the body.
pub struct Ctx<'a> {
    pub grammar: &'a Grammar,
    pub threshold: f32,
    pub rule: Rule,
    pub limits: Limits,
    /// The detector, fed with every frame of the utterance.
    pub vad: &'a Vad,
    /// A Yes/No question is open for this utterance ("sì" is a reflex only then).
    pub answering: bool,
    /// That question is whether to cancel something: a yes counts only when nothing else was said,
    /// and an answer that names cancelling is for Home Assistant.
    pub cancels: bool,
    /// The character has just asked something, that question or any other: a short answer ("sì")
    /// may have no words for the helper, so sound without words is not dropped.
    pub asked: bool,
    /// Where the listening cue began, in seconds of the utterance: after the wake word its audio
    /// begins before the cue. None: no cue was played, or not yet.
    pub cue_s: Option<f32>,
    /// Seconds since the utterance started.
    pub elapsed_s: f32,
}

/// What the verdict remembers between events; one per utterance.
#[derive(Debug, Clone, Default)]
pub struct GateState {
    /// When `E` was sent (elapsed seconds); cleared by an empty result (the helper goes on).
    end_sent_s: Option<f32>,
    /// The speech heard by then, in milliseconds, and where it ended, in seconds.
    end_speech_ms: u32,
    end_sound_s: f32,
    /// The detector's current end of speech was handled (reset when speech comes back).
    end_handled: bool,
    /// A result kept for the detector's end of speech (rule A).
    result: Option<(String, Vec<Word>, bool)>,
    /// Since when (elapsed) the partials cannot become a phrase.
    offending_since: Option<f32>,
    /// Sound without words: speech heard by then, waiting for more.
    no_words: Option<u32>,
    /// An empty result came: the sound until then had no words.
    emptied: bool,
    /// The helper found words, and no empty result took them back.
    words: bool,
    /// The partials had words since the last empty result, taken back or not.
    partial_words: bool,
    /// Where the last sound heard ended (seconds), once [`Vad::END_SILENCE_MS`] have followed it.
    sound_end: Option<f32>,
    /// The pauses that long between two sounds: from the end of one to the start of the next.
    pauses: Vec<(f32, f32)>,
    /// The end of speech (elapsed seconds) after the listening cue, in which an empty result found
    /// no words.
    cue_until: Option<f32>,
    /// When (elapsed) the detector last heard nobody speaking.
    over_at: f32,
    /// The verdict was given (anything but Hold/Flush).
    done: bool,
    why: &'static str,
}

impl GateState {
    pub fn new() -> GateState {
        GateState::default()
    }

    /// `E` was sent (and no empty result came since).
    pub fn end_sent(&self) -> bool {
        self.end_sent_s.is_some()
    }

    /// Why the last verdict was given, for the logs.
    pub fn why(&self) -> &'static str {
        self.why
    }

    /// The helper found words in the utterance (`[unk]` too: something said, outside the grammar).
    pub fn heard_words(&self) -> bool {
        self.words
    }

    /// The parts of the utterance Home Assistant does not get, in seconds: the listening cue (with
    /// the end of the name before it), up to a little before the end of speech that closed it, and
    /// the middle of every pause after it.
    ///
    /// Home Assistant gets a held utterance in one go and ends it by its own rule, 0.3 s of sound
    /// and then 0.7 s of silence: with the cue in it, or a word and a pause, it closes before the
    /// rest. Only the cue is left out, known by when it played: the helper finds no words in whole
    /// sentences too, so its empty results do not tell what is nobody's.
    fn left_out(&self) -> Vec<(f32, f32)> {
        let cue = self.cue_until.map(|t| (0.0, (t - SAID_MARGIN_S).max(0.0)));
        let from = cue.map_or(0.0, |c| c.1);
        let after = self.pauses.iter().filter(|p| p.0 >= from);
        cue.into_iter()
            .chain(after.map(|&(a, b)| (a + PAUSE_KEPT_S.0, b - PAUSE_KEPT_S.1)))
            .collect()
    }

    /// The utterance in `audio` (16 kHz) as Home Assistant gets it: all of it but the listening
    /// cue and what is too long in the pauses.
    pub fn said(&self, audio: &[i16]) -> Vec<i16> {
        without(audio, &self.left_out())
    }

    /// The same without the first sound of [`Self::said`] too, when a pause follows it: for when
    /// Home Assistant took that sound for the whole command and found no words in it. The silences
    /// of a command add up there, those between its words as well, so no pause is short enough to
    /// be sure of the rest.
    pub fn said_after_a_pause(&self, audio: &[i16]) -> Option<Vec<i16>> {
        let mut out = self.left_out();
        let first = usize::from(self.cue_until.is_some());
        out.get_mut(first)?.0 = 0.0;
        Some(without(audio, &out[first..]))
    }

    /// Keeps the pause between the last sound and the one that begins now, if it was long.
    fn pause(&mut self, vad: &Vad) {
        if vad.silence_ms() >= Vad::END_SILENCE_MS {
            self.sound_end = vad.span().map(|(_, b)| b);
        } else if let (Some(end), Some((start, _))) = (self.sound_end, vad.last_sound())
            && start > end
        {
            self.pauses.push((end, start));
            self.sound_end = None;
        }
    }

    /// Whether the last release came from a partial (the early release).
    pub fn released_by_partial(&self) -> bool {
        self.why == WHY_PARTIAL
    }
}

/// `audio` (16 kHz) without the parts in `out` (seconds, in order), in whole frames.
fn without(audio: &[i16], out: &[(f32, f32)]) -> Vec<i16> {
    let at = |s: f32| ((s * 1000.0) as usize / FRAME_MS as usize * FRAME).min(audio.len());
    let mut kept = Vec::with_capacity(audio.len());
    let mut from = 0;
    for &(a, b) in out {
        kept.extend_from_slice(&audio[from..at(a).max(from)]);
        from = at(b).max(from);
    }
    kept.extend_from_slice(&audio[from..]);
    kept
}

const WHY_PARTIAL: &str = "the partial is not a reflex";
/// [`GateState::why`] of a release because the helper is gone: whether there were words is not known.
pub const WHY_LOST: &str = "the helper stopped";
/// [`GateState::why`] of a release in which the detector heard speech and the helper no words.
pub const WHY_NO_WORDS: &str = "no words yet";

/// Kept before the end of speech that closed the listening cue: the soft beginning of the words
/// that follow it, well inside the [`Vad::END_SILENCE_MS`] of silence.
const SAID_MARGIN_S: f32 = 0.3;

/// What is kept of a long pause, after a sound and before the next one: their soft ends, in less
/// silence than ends a command for Home Assistant (0.7 s).
const PAUSE_KEPT_S: (f32, f32) = (0.1, 0.2);

/// The sound with which a command begins for Home Assistant. Less of it ends nothing there, and may
/// be a short word ("non") with the cue unheard.
const COMMAND_SPEECH_MS: u32 = 300;

/// A sound over this soon after the listening cue began is only the cue: it lasts 0.72 s, and was
/// over 0.56 to 0.74 s after it began in the journals of a device (28 and 29/12/2026). Tighter than
/// [`CUE_ECHO_S`]: quick answers to a question were over 0.8 to 1.15 s after it.
const CUE_ALONE_S: f32 = 0.9;

/// Sound that starts with the listening cue and ends before this may be only the cue coming back
/// from the speaker: it lasts 0.72 s, leaves the speaker a little late and rings in the room for
/// about 0.15 s more; the rest is margin, since the real echo was not measured.
pub const CUE_ECHO_S: f32 = 1.2;

/// The sound heard may be somebody's answer: enough of it, and not only the echo of the listening
/// cue that began at `cue_s` (None: there was no cue).
pub fn may_answer(vad: &Vad, cue_s: Option<f32>) -> bool {
    vad.speech_ms() >= Vad::MIN_SPEECH_MS
        && vad.span().is_some_and(|(a, b)| {
            cue_s.is_none_or(|cue| a > cue + WAKE_TAIL_S || b > cue + CUE_ECHO_S)
        })
}

/// All that was heard after the wake word is the end of the name. Without the cue's echo right
/// after it, that is a sound of its own: whatever the helper makes of it, it is no words.
fn only_the_name(ctx: &Ctx) -> bool {
    !ctx.asked && ctx.vad.span().is_some_and(|(_, b)| b <= WAKE_TAIL_S)
}

/// The words may begin this long after the cue did, the sound before them being the end of the name
/// and the cue ([`crate::vad::covered`] has the same for a cue at the start).
const WORDS_AFTER_CUE_S: f32 = 2.0;

/// After a cue that played later than the end of the name, an empty result is waited for until then:
/// the cue, the silence that ends it and the helper's time.
const CUE_JUDGED_S: f32 = 2.5;

/// The speech the words have to cover. A cue later than the end of the name is a sound of its own,
/// played in a silence: what was heard up to it is not held against the words that follow.
fn span_after_cue(ctx: &Ctx, span: Option<(f32, f32)>) -> Option<(f32, f32)> {
    let (a, b) = span?;
    let Some(cue) = ctx.cue_s.filter(|c| *c > WAKE_TAIL_S) else {
        return span;
    };
    let before = a <= WAKE_TAIL_S || (cue - SAID_MARGIN_S..=cue + WAKE_TAIL_S).contains(&a);
    let from = cue + WORDS_AFTER_CUE_S - 2.0 * crate::grammar::COVER_SLACK_S;
    Some((if before { a.max(from) } else { a }, b))
}

fn over(vad: &Vad) -> bool {
    vad.ended() || vad.nobody_spoke()
}

/// The verdict on one event. After anything but `Hold`/`Flush` the utterance is decided and
/// later events return `Hold`.
pub fn verdict(st: &mut GateState, ctx: &Ctx, ev: Event) -> Verdict {
    if st.done {
        return Verdict::Hold;
    }
    let v = step(st, ctx, ev);
    if !matches!(v, Verdict::Hold | Verdict::Flush) {
        st.done = true;
    }
    v
}

fn step(st: &mut GateState, ctx: &Ctx, ev: Event) -> Verdict {
    let now = ctx.elapsed_s;
    if over(ctx.vad) {
        st.over_at = now;
    } else {
        st.end_handled = false;
    }
    st.pause(ctx.vad);
    match ev {
        Event::HelperLost => {
            st.why = WHY_LOST;
            return Verdict::Release {
                live: st.end_sent_s.is_none(),
            };
        }
        Event::Partial { text, audio_s } => {
            if let Some(v) = partial(st, ctx, text, audio_s) {
                return v;
            }
        }
        Event::Final {
            text,
            words,
            endpoint,
        } => {
            let ended_at = if endpoint { None } else { st.end_sent_s.take() };
            // Not what a voice too soft for the detector said later.
            let name = words.iter().all(|w| w.end <= WAKE_TAIL_S + SAID_MARGIN_S);
            let (text, words) = if name && only_the_name(ctx) {
                ("", &[][..])
            } else {
                (text, words)
            };
            st.words = !text.trim().is_empty();
            if !st.words {
                st.emptied = true;
                // Not a sound that may be an answer ("sì"), nor one a partial had words in.
                let partial_words = std::mem::take(&mut st.partial_words);
                if ended_at.is_some()
                    && st.end_speech_ms >= COMMAND_SPEECH_MS
                    && ctx.cue_s.is_some_and(|cue| {
                        st.end_sound_s > cue && st.end_sound_s <= cue + CUE_ALONE_S
                    })
                    && !partial_words
                    && !(ctx.asked && may_answer(ctx.vad, ctx.cue_s))
                {
                    st.cue_until = ended_at;
                }
                if ctx.asked {
                    // What the partials had was no words after all.
                    st.offending_since = None;
                }
            }
            let decide_now = !endpoint || !matches!(ctx.rule, Rule::Covered) || over(ctx.vad);
            if decide_now {
                return decide(st, ctx, text, words);
            }
            if text.trim().is_empty() && words.is_empty() {
                // Empty, not over: the helper goes on decoding, never keep it for the end of
                // speech (the words said since would never be asked for with `E`).
                st.end_sent_s = None;
                st.no_words.get_or_insert(ctx.vad.speech_ms());
            } else {
                st.result = Some((text.to_string(), words.to_vec(), endpoint));
            }
        }
        Event::SpeechEnd | Event::Tick => {}
    }
    // The detector's end of speech, whichever event brought it.
    if over(ctx.vad) && !st.end_handled {
        st.end_handled = true;
        if let Some((text, words, _)) = st.result.take() {
            return decide(st, ctx, &text, &words);
        }
        if st.end_sent_s.is_none() {
            st.end_sent_s = Some(now);
            st.end_speech_ms = ctx.vad.speech_ms();
            st.end_sound_s = ctx.vad.span().map_or(0.0, |(_, b)| b);
            st.why = "end of speech";
            return Verdict::Flush;
        }
    }
    if let Some(t) = st.end_sent_s {
        if now - t >= ctx.limits.helper_wait_s && ctx.asked && !st.words {
            st.end_sent_s = None;
            st.no_words.get_or_insert(ctx.vad.speech_ms());
        } else if now - t >= ctx.limits.helper_wait_s {
            st.why = "no answer from the helper";
            return Verdict::Release { live: false };
        }
    }
    if let (Some(since), Some(k)) = (st.offending_since, ctx.limits.stability_s) {
        if now - since >= k {
            st.why = WHY_PARTIAL;
            return Verdict::Release { live: true };
        }
    }
    if st.no_words.is_some() && st.end_sent_s.is_none() {
        let silence_s = ctx.vad.silence_ms() as f32 / 1000.0;
        if ctx.asked && silence_s >= ctx.limits.asked_silence_s && may_answer(ctx.vad, ctx.cue_s) {
            st.why = WHY_NO_WORDS;
            return Verdict::Release { live: false };
        }
        if silence_s >= ctx.limits.no_words_silence_s {
            st.why = "no speech after sound without words";
            return Verdict::Quiet;
        }
    }
    let speaking_since = if ctx.asked && st.emptied {
        st.over_at
    } else {
        0.0
    };
    if st.end_sent_s.is_none() && now - speaking_since >= ctx.limits.max_listen_s {
        if ctx.asked && !st.words {
            // A fan, a hoover: not an answer.
            st.why = "a sound without words that does not stop";
            return Verdict::Quiet;
        }
        st.why = "still speaking";
        return Verdict::Release { live: true };
    }
    Verdict::Hold
}

/// The early release: None to go on with the common checks.
fn partial(st: &mut GateState, ctx: &Ctx, text: &str, audio_s: f32) -> Option<Verdict> {
    if audio_s < WAKE_TAIL_S {
        return None;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if !words.is_empty() {
        st.words = true;
        st.partial_words = true;
        st.no_words = None;
    }
    // While a question waits, the partials come from the answers' grammar: they never release
    // early (a "no no" is not the beginning of a phrase of the whole grammar, and is an answer).
    if ctx.answering || only_the_name(ctx) || fits(ctx.grammar, &words) {
        st.offending_since = None;
        return None;
    }
    let since = *st.offending_since.get_or_insert(ctx.elapsed_s);
    match ctx.limits.stability_s {
        Some(k) if ctx.elapsed_s - since >= k => {
            st.why = WHY_PARTIAL;
            Some(Verdict::Release { live: true })
        }
        _ => None,
    }
}

/// The partial can still become a phrase: it is the beginning of one, after up to
/// [`PARTIAL_LEAD_WORDS`] leading words. A partial has no word times, and Vosk shows its first
/// partial about a second into the audio, so the words of the wake tail (the end of "Okay
/// Alfred" heard as a word, `[unk]`) cannot be told by their time as the final rule does: any
/// leading word may be one. Not dropping them all: a partial of only such words must go on.
pub fn fits(g: &Grammar, words: &[&str]) -> bool {
    (0..=PARTIAL_LEAD_WORDS.min(words.len())).any(|k| {
        let rest = &words[k..];
        (k == 0 || !rest.is_empty())
            && !rest.contains(&"[unk]")
            && is_word_prefix(g, &rest.join(" "))
    })
}

/// Leading words a partial may hold before its phrase (the final rule drops up to two).
pub const PARTIAL_LEAD_WORDS: usize = 2;

/// `text` is a phrase of the grammar or the first words of one.
pub fn is_word_prefix(g: &Grammar, text: &str) -> bool {
    if text.is_empty() || g.phrases.contains_key(text) {
        return true;
    }
    let key = format!("{text} ");
    g.phrases
        .range(key.clone()..)
        .next()
        .is_some_and(|(p, _)| p.starts_with(&key))
}

/// The acceptance rule on a final result.
pub fn accept(ctx: &Ctx, text: &str, words: &[Word]) -> Decision {
    accept_in(ctx, text, words, ctx.vad.span())
}

/// [`accept`], the words weighed against the speech in `span`.
fn accept_in(ctx: &Ctx, text: &str, words: &[Word], span: Option<(f32, f32)>) -> Decision {
    match ctx.rule {
        Rule::Covered => ctx.grammar.decide_spoken(text, words, ctx.threshold, span),
        Rule::VoskOnly => vosk_only(ctx.grammar, text, words, ctx.threshold).0,
        Rule::TailCovered { slack_s } => match vosk_only(ctx.grammar, text, words, ctx.threshold) {
            (Decision::Accept(c), last_end) => match span {
                Some((_, b)) if b > last_end + slack_s => {
                    Decision::Reject("speech after the words")
                }
                _ => Decision::Accept(c),
            },
            (d, _) => d,
        },
    }
}

/// [`Grammar::decide`] with the drop of up to two leading words inside the wake tail (as
/// [`Grammar::decide_covered`], without the detector); also the end of the last word kept.
fn vosk_only(g: &Grammar, text: &str, words: &[Word], threshold: f32) -> (Decision, f32) {
    let last = words.last().map_or(0.0, |w| w.end);
    let d = g.decide(text, words, threshold);
    if matches!(d, Decision::Accept(_)) {
        return (d, last);
    }
    let lead = words.iter().take_while(|w| w.end <= WAKE_TAIL_S).count();
    for n in 1..=lead.min(2) {
        let rest = &words[n..];
        let rest_text = rest
            .iter()
            .map(|w| w.word.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let r = g.decide(&rest_text, rest, threshold);
        if matches!(r, Decision::Accept(_)) {
            return (r, last);
        }
    }
    (d, last)
}

/// The words cover all the speech heard since the utterance started.
fn nothing_else(vad: &Vad, words: &[Word]) -> bool {
    let (first, last) = (words.first(), words.last());
    first
        .zip(last)
        .is_some_and(|(a, b)| vad.covered_by(a.start, b.end, crate::grammar::COVER_SLACK_S))
}

fn decide(st: &mut GateState, ctx: &Ctx, text: &str, words: &[Word]) -> Verdict {
    let speaking = !over(ctx.vad);
    // Waiting for the answer to a question (the helper then decodes against the answers only):
    // "no", "no no", "sì sì" are answers whatever the speech around them. Not a yes to cancel
    // something: "sì, ma solo la luce" may come out as "sì".
    if ctx.answering
        && let Some(c) = ctx.grammar.answer_of(text, ctx.cancels)
        && words.iter().all(|w| w.conf >= ctx.threshold)
        && (!ctx.cancels || c != Command::Yes || nothing_else(ctx.vad, words))
    {
        st.why = "an answer";
        return Verdict::Act(c);
    }
    let span = if ctx.asked && st.emptied {
        ctx.vad.last_sound()
    } else {
        span_after_cue(ctx, ctx.vad.span())
    };
    let decision = match accept_in(ctx, text, words, span) {
        // The rule drops the first words of an utterance, which may be the "no" of "no, va bene".
        Decision::Accept(_) if ctx.cancels => Decision::Reject("not an answer"),
        d => d,
    };
    match decision {
        Decision::Accept(Command::Yes) if !ctx.answering => {
            st.why = "yes without a question";
            Verdict::Release { live: speaking }
        }
        Decision::Accept(c) => {
            st.why = "a reflex";
            Verdict::Act(c)
        }
        Decision::Empty => {
            // The helper goes on decoding the audio that follows: no `E` pending.
            st.end_sent_s = None;
            if speaking {
                st.no_words.get_or_insert(ctx.vad.speech_ms());
                Verdict::Hold
            } else if ctx.vad.speech_ms() < Vad::MIN_SPEECH_MS {
                st.why = "no speech";
                Verdict::Quiet
            } else if ctx.asked || ctx.elapsed_s < no_words_wait_s(ctx) {
                st.no_words.get_or_insert(ctx.vad.speech_ms());
                st.why = "no words yet, listening on";
                Verdict::Hold
            } else {
                st.why = WHY_NO_WORDS;
                Verdict::Release { live: true }
            }
        }
        Decision::Reject(why) if unfinished(text) => {
            let _ = why;
            st.why = "sentence not finished";
            Verdict::Release { live: true }
        }
        Decision::Reject(why) => {
            st.why = why;
            Verdict::Release { live: speaking }
        }
    }
}

/// [`Limits::no_words_wait_s`], or longer after a late cue: its echo is a sound without words.
fn no_words_wait_s(ctx: &Ctx) -> f32 {
    let cue = ctx.cue_s.map_or(0.0, |cue| cue + CUE_JUDGED_S);
    ctx.limits.no_words_wait_s.max(cue)
}

/// A sentence ending on a word that cannot end it (a preposition, an article, "e"): the speaker
/// paused in the middle ("metti una sveglia alle …").
pub fn unfinished(text: &str) -> bool {
    const OPEN: &[&str] = &[
        "alle", "alla", "allo", "al", "all", "a", "ad", "di", "del", "della", "da", "dal", "dalle",
        "tra", "fra", "per", "in", "con", "su", "e", "il", "lo", "la", "le", "gli", "un", "una",
        "uno", "at", "to", "for", "in", "of", "the", "a", "an", "and", "om", "op", "van", "voor",
        "tot", "naar", "met", "de", "het", "een", "en", "auf", "für", "von", "bis", "mit", "der",
        "dem", "um", "den", "die", "eine", "einen", "und",
    ];
    text.split_whitespace()
        .last()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .is_some_and(|w| OPEN.contains(&w.as_str()))
}

#[cfg(test)]
mod tests;
