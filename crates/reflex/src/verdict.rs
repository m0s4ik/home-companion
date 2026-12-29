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
//! | `Partial` | before [`WAKE_TAIL_S`] of audio | `Hold` |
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
    /// begins before the cue.
    pub cue_s: f32,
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

/// The sound heard may be somebody's answer: enough of it, and not only the listening cue's echo.
pub fn may_answer(vad: &Vad) -> bool {
    vad.speech_ms() >= Vad::MIN_SPEECH_MS
        && vad
            .span()
            .is_some_and(|(a, b)| a > WAKE_TAIL_S || b > CUE_ECHO_S)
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
            st.words = !text.trim().is_empty();
            if !st.words {
                st.emptied = true;
                // Not a sound that may be an answer ("sì"), nor one a partial had words in.
                let partial_words = std::mem::take(&mut st.partial_words);
                if ended_at.is_some()
                    && st.end_speech_ms >= COMMAND_SPEECH_MS
                    && st.end_sound_s <= ctx.cue_s + CUE_ALONE_S
                    && !partial_words
                    && !(ctx.asked && may_answer(ctx.vad))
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
        if ctx.asked && silence_s >= ctx.limits.asked_silence_s && may_answer(ctx.vad) {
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
    if ctx.answering || fits(ctx.grammar, &words) {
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
        ctx.vad.span()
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
            } else if ctx.asked || ctx.elapsed_s < ctx.limits.no_words_wait_s {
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
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn grammar() -> &'static Grammar {
        static G: OnceLock<Grammar> = OnceLock::new();
        G.get_or_init(|| {
            Grammar::parse(include_str!("../../../characters/alfred/grammar/it.toml")).unwrap()
        })
    }

    fn w(word: &str, conf: f32, start: f32, end: f32) -> Word {
        Word {
            word: word.into(),
            conf,
            start,
            end,
        }
    }

    /// Words evenly spread over `start..end`, all at `conf`.
    fn spread(text: &str, conf: f32, start: f32, end: f32) -> Vec<Word> {
        let t: Vec<&str> = text.split(' ').collect();
        let d = (end - start) / t.len() as f32;
        t.iter()
            .enumerate()
            .map(|(i, x)| w(x, conf, start + i as f32 * d, start + (i + 1) as f32 * d))
            .collect()
    }

    /// An utterance as the body runs it: 20 ms frames of tone (speech) or faint noise into the
    /// detector, a Tick per frame, the helper's events when the test says.
    struct Sim {
        vad: Vad,
        st: GateState,
        t: f32,
        rule: Rule,
        answering: bool,
        cancels: bool,
        asked: bool,
        cue_s: f32,
        limits: Limits,
        speech: Vec<(f32, f32)>,
        seed: u32,
    }

    impl Sim {
        fn new(rule: Rule, speech: &[(f32, f32)]) -> Sim {
            Sim {
                vad: Vad::new(),
                st: GateState::new(),
                t: 0.0,
                rule,
                answering: false,
                cancels: false,
                asked: false,
                cue_s: 0.0,
                limits: Limits::default(),
                speech: speech.to_vec(),
                seed: 12345,
            }
        }

        fn ctx(&self) -> Ctx<'_> {
            Ctx {
                grammar: grammar(),
                threshold: 0.8,
                rule: self.rule,
                limits: self.limits,
                vad: &self.vad,
                answering: self.answering,
                cancels: self.cancels,
                asked: self.asked,
                cue_s: self.cue_s,
                elapsed_s: self.t,
            }
        }

        fn frame(&mut self) {
            let mid = self.t + 0.01;
            let speaking = self.speech.iter().any(|&(a, b)| mid >= a && mid < b);
            let f: Vec<i16> = (0..crate::vad::FRAME)
                .map(|i| {
                    if speaking {
                        ((i as f32 * 0.2).sin() * 0.05 * 32767.0) as i16
                    } else {
                        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                        (((self.seed >> 16) as f32 / 32768.0 - 1.0) * 0.001 * 32767.0) as i16
                    }
                })
                .collect();
            self.vad.push(&f);
            self.t += 0.02;
        }

        /// Frames and ticks until `until`; the first verdict that is not Hold, with its time.
        fn run_to(&mut self, until: f32) -> Option<(f32, Verdict)> {
            while self.t + 0.01 < until {
                self.frame();
                let v = self.ev(Event::Tick);
                if v != Verdict::Hold {
                    return Some((self.t, v));
                }
            }
            None
        }

        fn ev(&mut self, ev: Event) -> Verdict {
            let mut st = std::mem::take(&mut self.st);
            let v = verdict(&mut st, &self.ctx(), ev);
            self.st = st;
            v
        }

        fn fin(&mut self, text: &str, words: &[Word], endpoint: bool) -> Verdict {
            self.ev(Event::Final {
                text,
                words,
                endpoint,
            })
        }
    }

    const C1: Rule = Rule::TailCovered { slack_s: 1.0 };

    /// R1: a phrase understood at 1.00 with voices behind (speech going on 2 s after the last
    /// word): today's rule rejects it (the bench kept it: see DEFAULT_RULE); the tail rule acts.
    #[test]
    fn r1_voices_behind() {
        let words = spread("attiva non disturbare", 1.0, 0.6, 2.0);
        for rule in [Rule::Covered, C1, Rule::VoskOnly] {
            let mut s = Sim::new(rule, &[(0.5, 4.0)]);
            assert_eq!(s.run_to(2.6), None);
            let v = s.fin("attiva non disturbare", &words, true);
            match rule {
                Rule::Covered => {
                    // Waits for the detector's end of speech, then rejects.
                    assert_eq!(v, Verdict::Hold);
                    let (at, v) = s.run_to(6.0).unwrap();
                    assert_eq!(v, Verdict::Release { live: false });
                    assert_eq!(s.st.why(), "speech outside the words");
                    assert!(at > 4.6, "{at}");
                }
                _ => assert_eq!(v, Verdict::Act(Command::DoNotDisturb { seconds: None })),
            }
        }
        assert_eq!(DEFAULT_RULE, Rule::Covered);
    }

    /// R2: the answer after a pause: the cue's echo, an empty result, then "no" at 1.95 s.
    #[test]
    fn r2_no_after_a_pause() {
        for rule in [DEFAULT_RULE, C1] {
            let mut s = Sim::new(rule, &[(0.0, 0.4), (1.95, 2.3)]);
            s.answering = true;
            s.asked = true;
            let (at, v) = s.run_to(2.0).unwrap();
            assert_eq!(v, Verdict::Flush, "{at}");
            assert!(s.st.end_sent());
            // Sound without words, early: listening on (no `E` pending, no restart).
            assert_eq!(s.fin("", &[], false), Verdict::Hold);
            assert!(!s.st.end_sent());
            let (_, v) = s.run_to(4.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            let words = [w("no", 1.0, 1.95, 2.25)];
            assert_eq!(s.fin("no", &words, false), Verdict::Act(Command::No));
        }
    }

    /// R3: "che ore sono" in one breath after the wake word, a junk word in the wake tail.
    #[test]
    fn r3_one_breath() {
        let mut words = vec![w("e", 1.0, 0.1, 0.4)];
        words.extend(spread("che ore sono", 1.0, 0.5, 1.2));
        for rule in [DEFAULT_RULE, C1, Rule::VoskOnly] {
            let mut s = Sim::new(rule, &[(0.0, 1.2)]);
            let (_, v) = s.run_to(3.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            assert_eq!(
                s.fin("e che ore sono", &words, false),
                Verdict::Act(Command::Time)
            );
        }
    }

    /// R4: more words after a phrase: the partial releases it; the final alone never acts under
    /// a rule with coverage.
    #[test]
    fn r4_more_after_a_phrase() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 3.0)]);
        s.run_to(1.2);
        let p = |text| Event::Partial { text, audio_s: 1.2 };
        assert_eq!(s.ev(p("che ore sono")), Verdict::Hold);
        assert_eq!(s.ev(p("che ore sono [unk]")), Verdict::Hold);
        let (at, v) = s.run_to(3.0).unwrap();
        assert_eq!(v, Verdict::Release { live: true });
        assert!(s.st.released_by_partial());
        assert!((at - 1.2 - DEFAULT_STABILITY_S).abs() < 0.03, "{at}");

        let words = spread("che ore sono", 1.0, 0.3, 1.2);
        for rule in [Rule::Covered, Rule::TailCovered { slack_s: 0.6 }] {
            let mut s = Sim::new(rule, &[(0.3, 2.0)]);
            s.limits.stability_s = None;
            let (_, v) = s.run_to(4.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            assert_eq!(
                s.fin("che ore sono", &words, false),
                Verdict::Release { live: false }
            );
        }
    }

    /// R5: a phrase followed by more words, seen in the partial.
    #[test]
    fn r5_timer_and_more() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 3.0)]);
        s.run_to(1.4);
        let p = |text| Event::Partial { text, audio_s: 1.4 };
        assert_eq!(s.ev(p("timer cinque minuti")), Verdict::Hold);
        assert_eq!(s.ev(p("timer cinque minuti [unk]")), Verdict::Hold);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Release { live: true });
        // With no stability, at once.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 3.0)]);
        s.limits.stability_s = Some(0.0);
        s.run_to(1.4);
        assert_eq!(
            s.ev(p("timer cinque minuti [unk]")),
            Verdict::Release { live: true }
        );
    }

    /// R6: a sentence cut on an open word.
    #[test]
    fn r6_unfinished() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.8)]);
        s.limits.stability_s = None;
        let (_, v) = s.run_to(3.0).unwrap();
        assert_eq!(v, Verdict::Flush);
        let words = spread("metti una sveglia alle", 1.0, 0.3, 1.8);
        assert_eq!(
            s.fin("metti una sveglia alle", &words, false),
            Verdict::Release { live: true }
        );
        assert!(unfinished("metti una sveglia alle"));
        assert!(!unfinished("che ore sono"));
        assert!(unfinished("zet de wekker om"));
        assert!(unfinished("zet een timer op"));
        assert!(!unfinished("hoe lang nog"));
        assert!(unfinished("stell einen wecker um"));
        assert!(unfinished("stell einen timer auf"));
        assert!(!unfinished("wie lange noch"));
        assert!(!unfinished("mach das"));
    }

    /// R7: noise only.
    #[test]
    fn r7_noise_only() {
        // Nobody spoke: the detector gives up after 5 s, the empty result ends it quietly.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.1)]);
        let (at, v) = s.run_to(6.0).unwrap();
        assert_eq!(v, Verdict::Flush);
        assert!(at >= 4.99, "{at}");
        assert_eq!(s.fin("", &[], false), Verdict::Quiet);

        // Sound without words at 1.5 s: listening on; at 4 s: Home Assistant, live.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.8)]);
        assert_eq!(s.run_to(1.5).unwrap().1, Verdict::Flush);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.8), (2.0, 3.4)]);
        s.run_to(1.6);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        assert_eq!(s.run_to(4.5).unwrap().1, Verdict::Flush);
        assert!(s.t > 3.9);
        assert_eq!(s.fin("", &[], false), Verdict::Release { live: true });

        // Sound without words and then silence: nobody is going to speak.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.8)]);
        s.run_to(1.6);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        let (at, v) = s.run_to(8.0).unwrap();
        assert_eq!(v, Verdict::Quiet);
        assert!(at >= 5.7, "{at}");
    }

    /// R7b: an empty endpoint result while sound goes on (rule A): not kept; the detector's end
    /// still asks the helper (`E`) for what it decoded since.
    #[test]
    fn r7b_empty_endpoint_while_speaking() {
        let words = spread("che ore sono", 1.0, 0.3, 6.2);
        let mut s = Sim::new(Rule::Covered, &[(0.3, 6.2)]);
        s.limits.stability_s = None;
        assert_eq!(s.run_to(5.3), None);
        assert_eq!(s.fin("", &[], true), Verdict::Hold);
        let (at, v) = s.run_to(7.9).unwrap();
        assert_eq!(v, Verdict::Flush, "{at}");
        assert!(s.st.end_sent());
        assert_eq!(
            s.fin("che ore sono", &words, false),
            Verdict::Act(Command::Time)
        );

        // The same, ending in an empty final: Home Assistant, live, as for sound without words.
        let mut s = Sim::new(Rule::Covered, &[(0.3, 6.2)]);
        s.limits.stability_s = None;
        assert_eq!(s.run_to(5.3), None);
        assert_eq!(s.fin("", &[], true), Verdict::Hold);
        assert_eq!(s.run_to(7.9).unwrap().1, Verdict::Flush);
        assert_eq!(s.fin("", &[], false), Verdict::Release { live: true });
    }

    /// R8: a first partial that is only `[unk]`: after the wake tail it releases; inside it,
    /// not.
    #[test]
    fn r8_unk_alone() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 3.0)]);
        s.run_to(0.6);
        assert_eq!(
            s.ev(Event::Partial {
                text: "[unk]",
                audio_s: 0.6
            }),
            Verdict::Hold
        );
        let (at, v) = s.run_to(3.0).unwrap();
        assert_eq!(v, Verdict::Release { live: true });
        assert!((at - 0.6 - DEFAULT_STABILITY_S).abs() < 0.03, "{at}");

        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 3.0)]);
        s.run_to(0.3);
        assert_eq!(
            s.ev(Event::Partial {
                text: "[unk]",
                audio_s: 0.3
            }),
            Verdict::Hold
        );
        assert_eq!(s.run_to(2.5), None);
    }

    /// R9: "sì" acts only with a question open.
    #[test]
    fn r9_yes() {
        for answering in [false, true] {
            let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 0.8)]);
            s.answering = answering;
            assert_eq!(s.run_to(2.0).unwrap().1, Verdict::Flush);
            let v = s.fin("sì", &[w("sì", 1.0, 0.3, 0.7)], false);
            if answering {
                assert_eq!(v, Verdict::Act(Command::Yes));
            } else {
                assert_eq!(v, Verdict::Release { live: false });
            }
        }
    }

    /// R10: one word under the threshold.
    #[test]
    fn r10_unsure() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.2)]);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        let mut words = spread("che ore sono", 1.0, 0.3, 1.2);
        words[1].conf = 0.6;
        assert_eq!(
            s.fin("che ore sono", &words, false),
            Verdict::Release { live: false }
        );
        assert_eq!(s.st.why(), "unsure");
    }

    /// R11: the helper's silence, the longest listen, the helper lost.
    #[test]
    fn r11_limits() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.2)]);
        let (at, v) = s.run_to(3.0).unwrap();
        assert_eq!(v, Verdict::Flush);
        let (at2, v) = s.run_to(6.0).unwrap();
        assert_eq!(v, Verdict::Release { live: false });
        assert!((at2 - at - 1.5).abs() < 0.03, "{at} {at2}");

        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 20.0)]);
        let (at, v) = s.run_to(20.0).unwrap();
        assert_eq!(v, Verdict::Release { live: true });
        assert!((at - 8.0).abs() < 0.03, "{at}");

        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.2)]);
        s.run_to(1.0);
        assert_eq!(s.ev(Event::HelperLost), Verdict::Release { live: true });
        let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.2)]);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        assert_eq!(s.ev(Event::HelperLost), Verdict::Release { live: false });
        // Decided: later events change nothing.
        assert_eq!(s.ev(Event::Tick), Verdict::Hold);
    }

    /// R12: several grammar words that are not one phrase, unsure.
    #[test]
    fn r12_not_one_phrase() {
        for (text, live) in [("tre per di sera", false), ("sera tre di la", true)] {
            let mut s = Sim::new(DEFAULT_RULE, &[(0.3, 1.8)]);
            s.limits.stability_s = None;
            assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
            let words = spread(text, 0.5, 0.3, 1.8);
            assert_eq!(s.fin(text, &words, false), Verdict::Release { live });
        }
    }

    /// R13: "radio" alone after the wake word is the radio; a sentence that mentions it is
    /// released to Home Assistant, by its partial while it is said or by the final rule.
    #[test]
    fn r13_radio_alone_or_in_a_sentence() {
        let mut s = Sim::new(DEFAULT_RULE, &[(0.5, 0.9)]);
        s.run_to(0.8);
        assert_eq!(
            s.ev(Event::Partial {
                text: "radio",
                audio_s: 0.8
            }),
            Verdict::Hold
        );
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        assert_eq!(
            s.fin("radio", &[w("radio", 0.95, 0.5, 0.9)], false),
            Verdict::Act(Command::RadioOn)
        );

        // "ho sentito alla radio che domani piove": the partial grows past the word.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.5, 3.0)]);
        s.run_to(1.6);
        let p = |text| Event::Partial { text, audio_s: 1.6 };
        assert_eq!(s.ev(p("[unk] radio")), Verdict::Hold);
        assert_eq!(s.ev(p("[unk] radio [unk]")), Verdict::Hold);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Release { live: true });
        assert!(s.st.released_by_partial());

        // Without the early release, the final rule: [unk] around it, or the word alone
        // inside longer speech.
        for (text, words) in [
            (
                "[unk] radio [unk]",
                vec![
                    w("[unk]", 0.9, 0.5, 1.4),
                    w("radio", 1.0, 1.5, 1.9),
                    w("[unk]", 0.9, 2.0, 3.0),
                ],
            ),
            ("radio", vec![w("radio", 1.0, 1.5, 1.9)]),
        ] {
            let mut s = Sim::new(DEFAULT_RULE, &[(0.5, 3.0)]);
            s.limits.stability_s = None;
            assert_eq!(s.run_to(5.0).unwrap().1, Verdict::Flush);
            assert_eq!(
                s.fin(text, &words, false),
                Verdict::Release { live: false },
                "{text}"
            );
        }
    }

    /// A question asked, then `speech`, the helper's result at each end of it (a word `sure`, over
    /// its sound; "" for none): what comes in the end, when and why.
    fn asked(
        answering: bool,
        speech: &[(f32, f32)],
        results: &[&str],
    ) -> (f32, Verdict, &'static str) {
        let mut s = Sim::new(DEFAULT_RULE, speech);
        (s.asked, s.answering) = (true, answering);
        for (i, text) in results.iter().enumerate() {
            let (at, v) = s.run_to(30.0).unwrap();
            if v != Verdict::Flush {
                return (at, v, s.st.why());
            }
            let words: Vec<Word> = match text.is_empty() {
                true => vec![],
                false => vec![w(text, 1.0, speech[i].0, speech[i].1)],
            };
            let v = s.fin(text, &words, false);
            if v != Verdict::Hold {
                return (at, v, s.st.why());
            }
        }
        let (at, v) = s.run_to(30.0).unwrap();
        (at, v, s.st.why())
    }

    /// R14: after a question, a "sì" too short for the helper is Home Assistant's, once the
    /// listening closes. Not asked anything (the wake word, a conversation mode window), it is
    /// waited on as before.
    #[test]
    fn r14_short_answer_without_words() {
        for answering in [false, true] {
            for speech in [&[(1.0, 1.3)][..], &[(0.1, 0.7), (1.0, 1.3)], &[(2.5, 3.1)]] {
                let (at, v, why) = asked(answering, speech, &[""]);
                assert_eq!(v, Verdict::Release { live: false }, "{speech:?}");
                assert_eq!(why, WHY_NO_WORDS);
                let end = speech.last().unwrap().1;
                assert!((at - end - 3.0).abs() < 0.05, "{speech:?}: {at}");
            }
        }
        let mut s = Sim::new(DEFAULT_RULE, &[(1.0, 1.3)]);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        assert_eq!(s.run_to(8.0).unwrap().1, Verdict::Quiet);
    }

    /// R15: after a question and a sound without words the listening goes on here: what is said
    /// next is a reflex as without the sound, whichever the sound and however late.
    #[test]
    fn r15_words_after_a_sound_without_words() {
        let grammar = grammar();
        for sound in [(1.0, 1.3), (0.1, 1.0), (0.1, 0.7)] {
            for start in [2.3, 3.2] {
                for (answering, text) in [
                    (true, "sì"),
                    (true, "no"),
                    (true, "annulla"),
                    (true, "basta"),
                    (false, "no"),
                    (false, "annulla"),
                    (false, "basta"),
                    (false, "ripeti"),
                ] {
                    let (_, v, why) = asked(answering, &[sound, (start, start + 0.4)], &["", text]);
                    assert_eq!(
                        v,
                        Verdict::Act(grammar.command(text).unwrap()),
                        "{sound:?}, {text} at {start} ({answering}): {why}"
                    );
                }
            }
        }
        // Two noises, and a word later than the longest utterance.
        let speech = [(1.0, 1.3), (3.5, 3.8), (6.0, 6.3), (8.6, 9.0)];
        let (_, v, _) = asked(true, &speech, &["", "", "", "basta"]);
        assert_eq!(v, Verdict::Act(Command::Silence));
        // A noise that never stops is not listened to for ever, nor sent; words in it are.
        let speech = [(1.0, 1.3), (3.0, 25.0)];
        let (at, v, why) = asked(true, &speech, &[""]);
        assert_eq!(v, Verdict::Quiet, "{why}");
        assert!((at - 11.0).abs() < 0.05, "{at}");
        let mut s = Sim::new(DEFAULT_RULE, &speech[1..]);
        (s.asked, s.answering) = (true, true);
        assert_eq!(s.run_to(5.0), None);
        let (text, audio_s) = ("[unk]", s.t);
        s.ev(Event::Partial { text, audio_s });
        assert_eq!(s.run_to(30.0).unwrap().1, Verdict::Release { live: true });
    }

    /// "Tolgo la tapparella delle sette?": a plain yes or no is the reflexes', an answer that
    /// names cancelling is Home Assistant's; to any other question "annulla" is a no.
    #[test]
    fn cancel_answers_the_question_whether_to_cancel() {
        let to_ha = Verdict::Release { live: false };
        for (cancels, text, want) in [
            (true, "sì", Verdict::Act(Command::Yes)),
            (true, "va bene", Verdict::Act(Command::Yes)),
            (true, "tienila", Verdict::Act(Command::No)),
            (true, "annulla", to_ha.clone()),
            (true, "sì annulla", to_ha.clone()),
            (true, "non annullare", to_ha),
            (false, "annulla", Verdict::Act(Command::No)),
        ] {
            let mut s = Sim::new(DEFAULT_RULE, &[(1.0, 1.8)]);
            (s.asked, s.answering, s.cancels) = (true, true, cancels);
            assert_eq!(s.run_to(4.0).unwrap().1, Verdict::Flush);
            let words = spread(text, 1.0, 1.0, 1.8);
            assert_eq!(s.fin(text, &words, false), want, "{text}");
        }
    }

    /// Vosk stops at the words it knows: there a yes counts only when nothing else was said. A no
    /// is a no whatever is around it, and so is any answer to the other questions.
    #[test]
    fn a_yes_to_a_cancel_is_all_that_was_said() {
        let to_ha = Verdict::Release { live: false };
        let yes = Verdict::Act(Command::Yes);
        for (cancels, speech, text, at, want) in [
            (true, vec![(0.6, 1.2)], "sì", (0.7, 1.0), yes.clone()),
            (true, vec![(0.6, 2.4)], "sì", (0.7, 1.0), to_ha.clone()),
            (true, vec![(0.6, 2.4)], "va bene", (1.9, 2.4), to_ha.clone()),
            (
                true,
                vec![(0.6, 1.4), (2.4, 2.8)],
                "sì",
                (2.4, 2.8),
                to_ha.clone(),
            ),
            (
                true,
                vec![(0.6, 2.4)],
                "no",
                (0.7, 1.0),
                Verdict::Act(Command::No),
            ),
            (false, vec![(0.6, 2.4)], "sì", (0.7, 1.0), yes),
        ] {
            let mut s = Sim::new(DEFAULT_RULE, &speech);
            (s.asked, s.answering, s.cancels) = (true, true, cancels);
            assert_eq!(s.run_to(speech[0].1 + 0.75).unwrap().1, Verdict::Flush);
            if speech.len() > 1 {
                assert_eq!(s.fin("", &[], false), Verdict::Hold);
                let _ = s.run_to(4.0);
            }
            let got = s.fin(text, &spread(text, 1.0, at.0, at.1), false);
            assert_eq!(got, want, "{cancels} {speech:?} {text}");
        }
    }

    /// The first word, said as soon as the microphone opens, is part of the answer: without it
    /// "non va bene" would be a yes.
    #[test]
    fn what_is_no_answer_to_a_cancel_is_never_cut_down_to_one() {
        let to_ha = Verdict::Release { live: false };
        for (cancels, text, first_conf, want) in [
            (true, "non va bene", 1.0, Verdict::Act(Command::No)),
            (true, "no va bene", 1.0, to_ha.clone()),
            (true, "[unk] va bene", 1.0, to_ha.clone()),
            (true, "sì certo", 0.6, to_ha),
            (true, "sì certo", 1.0, Verdict::Act(Command::Yes)),
            // Any other question, as ever.
            (false, "[unk] annulla", 1.0, Verdict::Act(Command::No)),
        ] {
            let mut s = Sim::new(DEFAULT_RULE, &[(0.1, 1.4)]);
            (s.asked, s.answering, s.cancels) = (true, true, cancels);
            let _ = s.run_to(4.0);
            let (first, rest) = text.split_once(' ').unwrap();
            let mut words = vec![w(first, first_conf, 0.1, 0.4)];
            words.extend(spread(rest, 1.0, 0.4, 1.4));
            let got = s.fin(text, &words, false);
            assert_eq!(got, want, "{cancels} {text} {first_conf}");
        }
    }

    /// R16: only the listening cue's echo: nobody spoke.
    #[test]
    fn r16_the_cue_alone_is_nobody() {
        for echo in [(0.1, 0.7), (0.1, 1.0), (0.2, 0.6), (0.4, 1.15)] {
            let (at, v, _) = asked(true, &[echo], &[""]);
            assert_eq!(v, Verdict::Quiet, "{echo:?}");
            assert!((at - echo.1 - 5.0).abs() < 0.05, "{echo:?}: {at}");
        }
        // Not with the cue, or well after it.
        for sound in [(0.6, 0.9), (0.1, 1.4)] {
            let (_, v, _) = asked(true, &[sound], &[""]);
            assert_eq!(v, Verdict::Release { live: false }, "{sound:?}");
        }
        // Nobody at all.
        assert_eq!(asked(true, &[(0.0, 0.1)], &[""]).1, Verdict::Quiet);
    }

    /// A helper that is late, or hung, after a question: as if it had found no words, until it says
    /// something else.
    #[test]
    fn r17_a_late_helper_after_a_question() {
        let late = |speech: &[(f32, f32)]| {
            let mut s = Sim::new(DEFAULT_RULE, speech);
            (s.asked, s.answering) = (true, true);
            assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
            s
        };
        let mut s = late(&[(1.0, 1.3)]);
        assert_eq!(s.run_to(3.9), None);
        let words = [w("sì", 1.0, 1.0, 1.3)];
        assert_eq!(s.fin("sì", &words, false), Verdict::Act(Command::Yes));
        // It never answers: sent when the listening closes, unless it was the cue.
        let (at, v) = late(&[(1.0, 1.3)]).run_to(9.0).unwrap();
        assert_eq!(v, Verdict::Release { live: false });
        assert!((at - 4.3).abs() < 0.05, "{at}");
        assert_eq!(late(&[(0.1, 0.7)]).run_to(9.0).unwrap().1, Verdict::Quiet);
        // It had words: sent at once, as ever.
        let mut s = late(&[(1.0, 1.3)]);
        let (text, audio_s) = ("sì", s.t);
        s.ev(Event::Partial { text, audio_s });
        let (at, v) = s.run_to(9.0).unwrap();
        assert_eq!(v, Verdict::Release { live: false });
        assert!((at - 3.5).abs() < 0.05, "{at}");
    }

    /// R18: Home Assistant gets what was said without the listening cue, and with the pauses short
    /// enough to be one command: whatever the helper makes of the sounds.
    #[test]
    fn r18_what_home_assistant_gets() {
        // `sounds`, each with its empty result `late` seconds after its end was heard, the last one
        // with `text`; then what is left out.
        let left_out = |cue_s, asked, sounds: &[(f32, f32)], late: f32, text: &str| {
            let mut s = Sim::new(DEFAULT_RULE, sounds);
            (s.cue_s, s.asked) = (cue_s, asked);
            for i in 0..sounds.len() {
                let (end, v) = s.run_to(30.0).unwrap();
                assert_eq!(v, Verdict::Flush, "{sounds:?}");
                s.run_to(end + late);
                let last = i + 1 == sounds.len();
                let _ = s.fin(if last { text } else { "" }, &[], false);
            }
            s.st.left_out()
        };
        let about = |got: &[(f32, f32)], want: &[(f32, f32)], why: &str| {
            let near = |a: f32, b: f32| (a - b).abs() < 0.05;
            let same = |(g, w): (&(f32, f32), &(f32, f32))| near(g.0, w.0) && near(g.1, w.1);
            assert!(
                got.len() == want.len() && got.iter().zip(want).all(same),
                "{why}: {got:?}, not {want:?}"
            );
        };
        for text in ["", "[unk]"] {
            for (why, cue_s, asked, sounds, late, want) in [
                // The journal of 29/12: the cue 0.54 s into the audio.
                (
                    "the cue",
                    0.54,
                    false,
                    &[(0.0, 1.17), (3.9, 5.58)][..],
                    0.06,
                    &[(0.0, 1.57)][..],
                ),
                // The voice is back before the result comes.
                (
                    "back soon",
                    0.0,
                    false,
                    &[(0.0, 0.7), (1.5, 3.0)],
                    0.3,
                    &[(0.0, 1.1)],
                ),
                (
                    "after a question",
                    0.0,
                    true,
                    &[(0.1, 0.8), (3.0, 4.5)],
                    0.02,
                    &[(0.0, 1.2)],
                ),
                // Not with the cue, or over too late to be only that: it may be somebody.
                (
                    "a word",
                    0.54,
                    false,
                    &[(1.5, 2.0), (4.0, 5.5)],
                    0.06,
                    &[(2.1, 3.8)],
                ),
                (
                    "a word right after the cue",
                    0.54,
                    false,
                    &[(0.0, 1.6), (4.0, 5.5)],
                    0.06,
                    &[(1.7, 3.8)],
                ),
                (
                    "a short yes",
                    0.0,
                    true,
                    &[(0.5, 0.8), (3.0, 4.5)],
                    0.02,
                    &[(0.9, 2.8)],
                ),
                (
                    "a short word with the cue unheard",
                    0.0,
                    false,
                    &[(0.6, 0.78), (3.0, 4.5)],
                    0.06,
                    &[(0.88, 2.8)],
                ),
                // The cue, then a sentence the helper does not get, then a noise.
                (
                    "three sounds",
                    0.0,
                    true,
                    &[(0.0, 0.7), (2.0, 3.5), (5.0, 5.4)],
                    0.02,
                    &[(0.0, 1.1), (3.6, 4.8)],
                ),
            ] {
                let got = left_out(cue_s, asked, sounds, late, text);
                about(&got, want, &format!("{why}, {text:?}"));
            }
        }

        // Words a partial had over the cue, taken back by the result: kept.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.8), (2.6, 4.0)]);
        s.run_to(0.7);
        let (text, audio_s) = ("che", s.t);
        assert_eq!(s.ev(Event::Partial { text, audio_s }), Verdict::Hold);
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        assert!(s.st.left_out().is_empty(), "still in the pause");
        s.run_to(3.0);
        about(&s.st.left_out(), &[(0.9, 2.4)], "a partial's words");
    }

    /// The audio without what is left out: whole frames, the rest as it was.
    #[test]
    fn said_leaves_out_the_cue_and_the_long_pauses() {
        // Each sample is its frame's number.
        let audio: Vec<i16> = (0..FRAME * 300).map(|i| (i / FRAME) as i16).collect();
        let mut st = GateState::new();
        assert_eq!(st.said(&audio), audio);
        st.cue_until = Some(1.3);
        st.pauses = vec![(0.6, 2.0), (3.0, 5.0)];
        let said = st.said(&audio);
        let frames: Vec<i16> = said.iter().step_by(FRAME).copied().collect();
        let near = |a: i16, b: i16| (a - b).abs() <= 1;
        assert!(near(frames[0], 50), "{}", frames[0]);
        let cuts: Vec<(i16, i16)> = (frames.windows(2).map(|w| (w[0], w[1])))
            .filter(|(a, b)| b - a != 1)
            .collect();
        assert_eq!(cuts.len(), 1, "{cuts:?}");
        assert!(near(cuts[0].0, 154) && near(cuts[0].1, 240), "{cuts:?}");
        assert_eq!(said.len() % FRAME, 0);
        // Without its first sound as well: from a little before the second.
        let rest = st.said_after_a_pause(&audio).unwrap();
        assert!(near(rest[0], 240), "{}", rest[0]);
        assert!(audio.ends_with(&rest));
        st.pauses.clear();
        assert_eq!(st.said_after_a_pause(&audio), None, "the cue alone");
        st.pauses = vec![(0.6, 2.0), (3.0, 5.0)];
        // Shorter than what it says to leave out: nothing left, no panic.
        assert!(st.said(&audio[..FRAME * 10]).is_empty());
    }

    /// Whether the helper found words: `[unk]` is one, an empty result takes the partials back.
    #[test]
    fn heard_words() {
        let mut s = Sim::new(DEFAULT_RULE, &[(1.0, 1.3), (3.0, 3.4)]);
        s.asked = true;
        assert_eq!(s.run_to(1.8), None);
        assert!(!s.st.heard_words());
        let partial = |s: &mut Sim, text: &str| {
            let audio_s = s.t;
            assert_eq!(s.ev(Event::Partial { text, audio_s }), Verdict::Hold);
            assert!(s.st.heard_words());
        };
        partial(&mut s, "[unk]");
        assert_eq!(s.run_to(3.0).unwrap().1, Verdict::Flush);
        assert_eq!(s.fin("", &[], false), Verdict::Hold);
        assert!(!s.st.heard_words());
        // Nor do they send it on by themselves.
        assert_eq!(s.run_to(3.3), None);
        partial(&mut s, "basta");
    }

    /// Vosk's own end of speech under rule A waits for the detector; under B and C it decides.
    #[test]
    fn endpoint_before_the_detector() {
        let words = spread("che ore sono", 1.0, 0.3, 1.0);
        let mut s = Sim::new(Rule::Covered, &[(0.3, 1.0)]);
        s.run_to(1.4);
        assert_eq!(s.fin("che ore sono", &words, true), Verdict::Hold);
        let (_, v) = s.run_to(3.0).unwrap();
        assert_eq!(v, Verdict::Act(Command::Time));
        let mut s = Sim::new(C1, &[(0.3, 1.0)]);
        s.run_to(1.4);
        assert_eq!(
            s.fin("che ore sono", &words, true),
            Verdict::Act(Command::Time)
        );
    }

    #[test]
    fn prefixes() {
        let g = grammar();
        let fit = |t: &str| fits(g, &t.split_whitespace().collect::<Vec<_>>());
        assert!(fit(""));
        assert!(fit("che ore"));
        assert!(fit("che ore sono"));
        assert!(fit("metti un timer di"));
        assert!(!fit("che ore sono a"));
        assert!(!fit("[unk]"));
        assert!(!fit("che ore [unk]"));
        // Up to two leading words (the wake tail) may come before a phrase.
        assert!(fit("riso che ore"));
        assert!(fit("[unk] e che ore sono"));
        assert!(!fit("a b c che ore"));
        assert!(!fit("riso"));
        assert!(is_word_prefix(g, "attiva non"));
        assert!(!is_word_prefix(g, "attiva il"));
    }
}
