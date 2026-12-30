// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

    use super::*;
    use std::sync::OnceLock;

    fn grammar() -> &'static Grammar {
        static G: OnceLock<Grammar> = OnceLock::new();
        G.get_or_init(|| {
            Grammar::parse(include_str!("../../../../characters/alfred/grammar/it.toml")).unwrap()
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
        cue_s: Option<f32>,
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
                cue_s: Some(0.0),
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
            (s.cue_s, s.asked) = (Some(cue_s), asked);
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

    /// The end of the name, then a silence: with no cue over it that is a sound of its own, and
    /// whatever the helper makes of it the listening goes on.
    #[test]
    fn r19_the_name_alone_is_no_words() {
        for (cue_s, asked) in [(None, false), (Some(1.16), false), (None, true)] {
            let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.3), (2.4, 3.4)]);
            (s.cue_s, s.asked) = (cue_s, asked);
            let (end, v) = s.run_to(3.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            let (text, audio_s) = ("[unk]", s.t);
            assert_eq!(s.ev(Event::Partial { text, audio_s }), Verdict::Hold);
            let v = s.fin("[unk]", &[w("[unk]", 1.0, 0.0, 0.3)], false);
            if asked {
                // After a question that may be the answer.
                assert_eq!(v, Verdict::Release { live: false });
                continue;
            }
            assert_eq!(v, Verdict::Hold, "{cue_s:?}");
            assert!((end - 1.0).abs() < 0.05, "{end}");
            let (_, v) = s.run_to(9.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            let words = [w("che", 1.0, 2.4, 2.7), w("ore sono", 1.0, 2.7, 3.4)];
            let v = s.fin("che ore sono", &words, false);
            assert_eq!(v, Verdict::Act(Command::Time), "{cue_s:?}");
        }
        // Said too softly for the detector: words all the same.
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.3)]);
        s.cue_s = None;
        s.run_to(1.2);
        let words = [w("che ore sono", 1.0, 0.6, 1.2)];
        let v = s.fin("che ore sono", &words, false);
        assert_eq!(v, Verdict::Act(Command::Time));
    }

    /// The cue after a pause (1.16 s): its echo is neither words nor held against the reflex said
    /// up to 2 s after it began, and Home Assistant does not get it.
    #[test]
    fn r20_a_late_cue_is_nobody() {
        const CUE: (f32, f32) = (1.2, 1.9);
        let said = |words_at: f32, tail: bool| {
            let mut s = Sim::new(DEFAULT_RULE, &[CUE, (words_at, words_at + 1.0)]);
            s.cue_s = Some(1.16);
            if tail {
                s.speech.push((0.0, 0.3));
                s.cue_s = None;
                assert_eq!(s.run_to(1.16).unwrap().1, Verdict::Flush);
                assert_eq!(s.fin("", &[], false), Verdict::Hold);
                s.run_to(1.16);
                s.cue_s = Some(1.16);
            }
            // Its empty result as late as on a device, past the usual 3 s.
            let (end, v) = s.run_to(9.0).unwrap();
            assert_eq!(v, Verdict::Flush);
            assert!((end - 2.6).abs() < 0.05, "{end}");
            s.run_to(3.05);
            assert_eq!(s.fin("", &[], false), Verdict::Hold, "not live to nobody");
            s
        };
        for tail in [false, true] {
            for (at, acts) in [(3.1, true), (4.2, false)] {
                let mut s = said(at, tail);
                assert_eq!(s.run_to(9.0).unwrap().1, Verdict::Flush);
                let words = [w("che", 1.0, at, at + 0.4), w("ore sono", 1.0, at + 0.4, at + 1.0)];
                let v = s.fin("che ore sono", &words, false);
                let to_ha = Verdict::Release { live: false };
                let want = if acts { Verdict::Act(Command::Time) } else { to_ha };
                assert_eq!(v, want, "tail {tail}, words at {at}");
                let out = s.st.left_out();
                assert!(out[0].0 == 0.0 && (out[0].1 - 2.3).abs() < 0.05, "{out:?}");
            }
        }
        // The voice right after the cue, in one sound with it.
        let mut s = Sim::new(DEFAULT_RULE, &[(1.2, 1.9), (2.2, 3.2)]);
        s.cue_s = Some(1.16);
        assert_eq!(s.run_to(9.0).unwrap().1, Verdict::Flush);
        let words = [w("che", 1.0, 2.2, 2.6), w("ore sono", 1.0, 2.6, 3.2)];
        let v = s.fin("che ore sono", &words, false);
        assert_eq!(v, Verdict::Act(Command::Time));
    }

    /// Without a cue no sound is its echo: a short one after a question may be the answer.
    #[test]
    fn r21_no_cue_no_echo() {
        let mut vad = Vad::new();
        let mut s = Sim::new(DEFAULT_RULE, &[(0.1, 0.8)]);
        s.run_to(2.0);
        std::mem::swap(&mut vad, &mut s.vad);
        assert!(!may_answer(&vad, Some(0.0)));
        assert!(may_answer(&vad, None));
        let mut s = Sim::new(DEFAULT_RULE, &[(0.0, 0.8), (2.6, 4.0)]);
        s.cue_s = None;
        s.run_to(9.0);
        s.fin("", &[], false);
        s.run_to(3.0);
        assert_eq!(s.st.left_out().len(), 1);
        assert!(s.st.left_out()[0].0 > 0.8, "only the pause");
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
