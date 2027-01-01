use bluepencil::engine::{Assessment, TrackedFinding};
use bluepencil::{
    AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth, Diagnostic, Document, Format, Lexicons,
    Span,
};
use std::collections::BTreeMap;

fn engine(text: &str, format: Format) -> AnalysisEngine {
    AnalysisEngine::new("test", text, format, AnalysisConfig::default(), Lexicons::default()).unwrap()
}
fn agreement_engine(text: &str, format: Format) -> AnalysisEngine {
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Agreement], ..Default::default() };
    AnalysisEngine::new("test", text, format, config, Lexicons::shared()).unwrap()
}
fn finish(engine: &mut AnalysisEngine) {
    while engine.pending() > 0 {
        let delta = engine.advance(16, &CancellationToken::default());
        assert!(!delta.resource_limited);
    }
}
fn normalized(engine: &AnalysisEngine) -> Vec<(String, String, Span)> {
    engine.findings(None).into_iter().map(|f| (f.finding.rule.to_owned(), f.finding.message, f.finding.span)).collect()
}
fn assert_matches_fresh(engine: &mut AnalysisEngine) -> AnalysisEngine {
    finish(engine);
    let mut fresh = AnalysisEngine::new(
        "test",
        engine.document().source.clone(),
        engine.document().format,
        engine.config().clone(),
        Lexicons::default(),
    )
    .unwrap();
    finish(&mut fresh);
    assert_eq!(normalized(engine), normalized(&fresh));
    fresh
}
fn assert_fresh(engine: &mut AnalysisEngine) {
    let fresh = assert_matches_fresh(engine);
    let expected_echoes: Vec<_> = bluepencil::analysis::echoes::echoes(
        engine.document(),
        &Lexicons::shared(),
        engine.config().echo_window,
        engine.config().echo_min_length,
        &Default::default(),
        engine.config().include_names,
    )
    .into_iter()
    .map(|e| (format!("echo: \"{}\" repeated within {} words", e.word, e.distance), e.second))
    .collect();
    let actual_echoes: Vec<_> = engine
        .findings(None)
        .into_iter()
        .filter(|f| f.finding.rule == "echo")
        .map(|f| (f.finding.message, f.finding.span))
        .collect();
    assert_eq!(actual_echoes, expected_echoes);
    let expected_repeats: std::collections::BTreeSet<_> = bluepencil::analysis::repetition::repeats(
        engine.document(),
        &Lexicons::shared(),
        engine.config().repeat_min,
        engine.config().repeat_max,
        engine.config().repeat_count,
    )
    .into_iter()
    .flat_map(|repeat| {
        repeat
            .spans
            .into_iter()
            .map(move |span| (format!("\"{}\" appears {} times", repeat.phrase, repeat.count), span))
    })
    .collect();
    let actual_repeats = engine
        .findings(None)
        .into_iter()
        .filter(|f| f.finding.rule == "repeated-phrase")
        .map(|f| (f.finding.message, f.finding.span))
        .collect();
    assert_eq!(expected_repeats, actual_repeats);
    assert_eq!(
        serde_json::to_value(bluepencil::analysis::readability::document(engine.document())).unwrap(),
        serde_json::to_value(bluepencil::stats::readability::score(
            fresh.document().sentences(),
            &fresh.document().source
        ))
        .unwrap()
    );
    assert_eq!(
        serde_json::to_value(bluepencil::analysis::counts::Counts::of(engine.document())).unwrap(),
        serde_json::to_value(bluepencil::analysis::counts::Counts::of(fresh.document())).unwrap()
    );
    let mut a: Vec<_> = engine.document().frequencies().collect();
    a.sort_unstable();
    let mut b: Vec<_> = fresh.document().frequencies().collect();
    b.sort_unstable();
    assert_eq!(a, b);
    for limit in [0, 1, 3, 10] {
        let ranked = bluepencil::analysis::frequency::frequency(
            std::slice::from_ref(engine.document()),
            &Lexicons::shared(),
            false,
            3,
        );
        assert_eq!(
            bluepencil::analysis::frequency::top(
                std::slice::from_ref(engine.document()),
                &Lexicons::shared(),
                false,
                3,
                limit
            ),
            ranked.into_iter().take(limit).collect::<Vec<_>>()
        );
    }
    assert_eq!(
        engine.document().sentences().map(|s| s.span).collect::<Vec<_>>(),
        fresh.document().sentences().map(|s| s.span).collect::<Vec<_>>()
    );
    for (byte, _) in engine.document().source.char_indices().chain([(engine.document().source.len(), ' ')]) {
        assert_eq!(engine.document().position(byte), fresh.document().position(byte));
        assert_eq!(engine.document().utf16_position(byte), fresh.document().utf16_position(byte));
        let p = engine.document().utf16_position(byte);
        assert_eq!(engine.document().byte_offset(p.line, p.column), Some(byte));
    }
}
fn apply(state: &mut BTreeMap<u64, TrackedFinding>, delta: AnalysisDelta) {
    for id in delta.removed {
        state.remove(&id);
    }
    for relocation in delta.relocated {
        let shift = relocation.to as isize - relocation.from as isize;
        for f in state.values_mut().filter(|f| f.owner == relocation.owner) {
            f.finding.span.start = f.finding.span.start.wrapping_add_signed(shift);
            f.finding.span.end = f.finding.span.end.wrapping_add_signed(shift);
            if let Some(related) = &mut f.related {
                related.start = related.start.wrapping_add_signed(shift);
                related.end = related.end.wrapping_add_signed(shift);
            }
        }
    }
    for finding in delta.added {
        assert!(state.insert(finding.id, finding).is_none());
    }
}

#[test]
fn edits_segmentation_markup_quote_state_and_reordering_equal_fresh() {
    for format in [Format::Plain, Format::Markdown, Format::Fountain] {
        let text = "# One\n\n🌊 She moved very slowly. She was quickly forgotten.\n\nMara said, \"Wait.\"\n\n# Two\n\nShe kept a hand on the latch.\n\nShe kept a hand on the latch.\n\nShe kept a hand on the latch.\n";
        let mut e = engine(text, format);
        assert_fresh(&mut e);
        for (needle, replacement) in [
            ("slowly", "carefully"),
            ("Wait.", "Wait? I am ready!"),
            ("\"Wait", "Wait"),
            ("# Two", "# New chapter"),
            ("forgotten.", "forgotten\n\nAgain."),
            ("# One", "```text\n# One"),
            ("# New chapter", "```\n# New chapter"),
        ] {
            let at = e.document().source.find(needle).unwrap();
            e.replace(e.revision(), Span::new(at, at + needle.len()), replacement).unwrap();
            assert_fresh(&mut e);
        }
        let source = e.document().source.clone();
        let split = source.find("Mara").unwrap();
        let reordered = format!("{}\n\n{}", &source[split..], &source[..split]);
        e.replace(e.revision(), Span::new(0, source.len()), &reordered).unwrap();
        assert_fresh(&mut e);
    }
}

#[test]
fn echoes_follow_lines_that_become_headings_and_stop_being_ones() {
    for text in [
        "CHAPTER I. Sand\nCHAPTER II. Salt\n\nCHAPTER III. Stone\n",
        "| Part | Title |\n| --- | --- |\n| Chapter One | Sand |\n| Chapter Two | Salt |\n| Chapter Three | Stone |\n",
    ] {
        let mut e = engine(text, Format::Markdown);
        assert_fresh(&mut e);
        for (needle, replacement) in [("Sand", "sand"), ("Salt", "salt"), ("sand", "Sand"), ("Stone", "stone")] {
            let at = e.document().source.find(needle).unwrap();
            e.replace(e.revision(), Span::new(at, at + needle.len()), replacement).unwrap();
            assert_fresh(&mut e);
        }
    }
}

#[test]
fn delta_replay_supersession_and_unchanged_work_are_exact() {
    let mut e = engine(
        "She moved slowly.\n\nHe spoke very quietly.\n\nA hand on the latch.\n\nA hand on the latch.\n\nA hand on the latch.",
        Format::Plain,
    );
    let mut state = BTreeMap::new();
    while e.pending() > 0 {
        apply(&mut state, e.advance(1, &CancellationToken::default()));
    }
    let work = serde_json::to_value(e.counters()).unwrap();
    let source = e.document().source.clone();
    apply(&mut state, e.replace(e.revision(), Span::new(0, source.len()), &source).unwrap());
    assert_eq!(e.pending(), 0);
    assert_eq!(serde_json::to_value(e.counters()).unwrap(), work);
    let revision = e.revision();
    apply(&mut state, e.replace(revision, Span::new(0, 0), "Élodie waited.\n\n").unwrap());
    assert!(e.replace(revision, Span::new(0, 0), "obsolete").is_err());
    let token = CancellationToken::default();
    token.cancel();
    let cancelled = e.advance(usize::MAX, &token);
    assert!(cancelled.cancelled);
    assert!(cancelled.added.is_empty());
    apply(&mut state, cancelled);
    let at = e.document().source.find("quietly").unwrap();
    apply(&mut state, e.replace(e.revision(), Span::new(at, at + 7), "calmly").unwrap());
    while e.pending() > 0 {
        apply(&mut state, e.advance(1, &CancellationToken::default()));
    }
    let expected: BTreeMap<_, _> = e.findings(None).into_iter().map(|f| (f.id, f)).collect();
    assert_eq!(serde_json::to_value(state).unwrap(), serde_json::to_value(expected).unwrap());
    assert_fresh(&mut e);
    assert!(e.counters().retokenized_words < 2 * e.document().word_count());
}

#[test]
fn selection_depth_budgets_and_unicode_reject_invalid_input() {
    let mut e = engine("😀 She moved very slowly.\n\nShe moved very quietly.", Format::Plain);
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs, Diagnostic::Echoes],
        depth: Depth::Immediate,
        ..Default::default()
    };
    e.configure(config.clone()).unwrap();
    assert_eq!(e.pending(), 0);
    assert!(e.status().iter().all(|s| s.assessment == Assessment::Unassessed));
    assert!(e.replace(e.revision(), Span::new(1, 2), "x").is_err());
    assert!(e.replace(e.revision(), Span { start: 6, end: 5 }, "x").is_err());
    assert_eq!(e.document().byte_offset(1, 2), None);
    e.configure(AnalysisConfig { depth: Depth::Local, ..config }).unwrap();
    finish(&mut e);
    assert_eq!(e.status()[0].assessment, Assessment::Finalized);
    assert_eq!(e.status()[1].assessment, Assessment::Unassessed);
    let counter = e.counters().local_paragraphs;
    e.configure(AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs],
        depth: Depth::Global,
        memory_budget_bytes: 1,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(e.pending(), 0);
    assert_eq!(e.counters().local_paragraphs, counter);
    e.clear_caches();
    assert!(e.advance(8, &CancellationToken::default()).resource_limited);
    assert!(e.pending() > 0);
}

#[test]
fn deterministic_unicode_edits_keep_sparse_offsets_and_boundaries_exact() {
    let mut doc = Document::mechanical(
        "test",
        format!("{}🌊\n\n{}é\n\n{}", "a ".repeat(700), "b ".repeat(700), "石 ".repeat(500)),
        Format::Plain,
    );
    let mut random = 7u64;
    for i in 0..80 {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let boundaries: Vec<_> = doc.source.char_indices().map(|(at, _)| at).chain([doc.source.len()]).collect();
        let a = random as usize % boundaries.len();
        let b = (a + i % 9).min(boundaries.len() - 1);
        let replacement = ["é", "\n\n", "🌊 alpha. ", "", "石\n"][i % 5];
        doc.replace(Span::new(boundaries[a], boundaries[b]), replacement).unwrap();
        let fresh = Document::mechanical("test", doc.source.clone(), Format::Plain);
        assert_eq!(doc.word_count(), fresh.word_count());
        assert_eq!(
            doc.paragraphs.iter().map(|p| p.span).collect::<Vec<_>>(),
            fresh.paragraphs.iter().map(|p| p.span).collect::<Vec<_>>()
        );
        for byte in doc.source.char_indices().map(|(at, _)| at).chain([doc.source.len()]) {
            assert_eq!(doc.utf16_position(byte), fresh.utf16_position(byte));
            assert_eq!(doc.position(byte), fresh.position(byte));
        }
    }
}

#[test]
fn echo_state_converges_and_ngram_updates_are_paragraph_local() {
    let text = "The lantern glowed very quietly.\n\nShe opened the window very slowly.\n\n".repeat(250);
    let mut e = engine(&text, Format::Plain);
    assert_fresh(&mut e);
    let echo_before = e.counters().echo_paragraphs;
    let grams_before = e.counters().ngram_paragraphs;
    let at = e.document().source.find("slowly").unwrap();
    e.replace(e.revision(), Span::new(at, at + 6), "calmly").unwrap();
    assert_fresh(&mut e);
    assert!(e.counters().echo_paragraphs - echo_before < 12);
    assert_eq!(e.counters().ngram_paragraphs - grams_before, 1);
}

#[cfg(feature = "graph")]
#[test]
fn corrected_evidence_is_revision_checked_and_reassessed() {
    let source = "Mara waited near the lantern. \"I am here,\" Mara said. The lantern glowed.";
    let mut e = engine(source, Format::Plain);
    finish(&mut e);
    let evidence = std::sync::Arc::new(
        bluepencil::narrative_graph::analyze_document(&e.document().prose, &Default::default()).unwrap(),
    );
    let delta = e.set_evidence(e.revision(), evidence.clone()).unwrap();
    assert!(!delta.removed.is_empty());
    assert_fresh(&mut e);
    e.replace(e.revision(), Span::new(0, 4), "Elena").unwrap();
    assert!(e.set_evidence(0, evidence).is_err());
}

#[cfg(feature = "graph")]
#[test]
fn echoes_lose_supplied_evidence_without_an_abandoned_scan() {
    let source = "Mara watched the lantern. The lantern swayed. \"Stay,\" Mara said.";
    let config =
        AnalysisConfig { diagnostics: vec![Diagnostic::Echoes], extract_evidence: false, ..Default::default() };
    let doc = Document::mechanical("t", source, Format::Plain);
    let evidence =
        std::sync::Arc::new(bluepencil::narrative_graph::analyze_document(&doc.prose, &Default::default()).unwrap());
    let mut e = AnalysisEngine::from_document(doc, config, Lexicons::shared()).unwrap();
    e.set_evidence(0, evidence).unwrap();
    finish(&mut e);
    assert_eq!(e.status()[0].assessment, Assessment::Finalized);
    e.replace(e.revision(), Span::new(0, 4), "Elena").unwrap();
    finish(&mut e);
    assert_eq!((e.pending(), e.status()[0].assessment), (0, Assessment::Unassessed));
}

#[test]
fn progressing_inside_an_oversized_sentence_preserves_exact_findings_after_supersession() {
    let source = format!("😀 {} lantern quietly.", "the north window closed ".repeat(780));
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs, Diagnostic::Echoes, Diagnostic::Repetition, Diagnostic::Pov],
        include_names: true,
        ..Default::default()
    };
    let make =
        |source: &str| AnalysisEngine::new("test", source, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
    let mut retained = make(&source);
    let first = retained.advance(1, &CancellationToken::default());
    assert_eq!(first.work.local_paragraphs, 0);
    assert!(first.pending > 0);
    let cancelled = CancellationToken::default();
    cancelled.cancel();
    let paused = retained.advance(usize::MAX, &cancelled);
    assert!(paused.cancelled && paused.added.is_empty());
    retained.replace(retained.revision(), Span::new(0, 4), "é").unwrap();
    finish(&mut retained);
    let mut fresh = make(&retained.document().source);
    finish(&mut fresh);
    assert_eq!(normalized(&retained), normalized(&fresh));
}

#[test]
fn same_size_edit_preserves_unaffected_repeat_selection_and_rechecks_crossings() {
    let source = "She moved quietly.\n\nHe opened the long black gate.\n\nShe opened the long black gate.\n\nI opened the long black gate.";
    let mut e = engine(source, Format::Plain);
    finish(&mut e);
    let ids = |e: &AnalysisEngine| {
        e.findings(None).into_iter().filter(|f| f.finding.rule == "repeated-phrase").map(|f| f.id).collect::<Vec<_>>()
    };
    let before = ids(&e);
    assert!(!before.is_empty());
    let at = source.find("quietly").unwrap();
    e.replace(e.revision(), Span::new(at, at + 7), "quickly").unwrap();
    finish(&mut e);
    assert_eq!(ids(&e), before);
    assert_eq!(e.counters().repetition_selections_reused, 1);
    let at = e.document().source.find("black").unwrap();
    e.replace(e.revision(), Span::new(at, at + 5), "green").unwrap();
    assert_fresh(&mut e);
    assert_ne!(ids(&e), before);
}

#[test]
fn reducing_depth_removes_deeper_findings_and_reenabling_matches_fresh() {
    let mut retained = engine("A lantern glowed. She grabbed the lantern and moved slowly.", Format::Plain);
    finish(&mut retained);
    assert!(retained.findings(None).iter().any(|finding| finding.finding.rule == "echo"));
    let full = retained.config().clone();
    let shallow = AnalysisConfig { depth: Depth::Local, ..full.clone() };
    let delta = retained.configure(shallow).unwrap();
    assert!(!delta.removed.is_empty());
    assert!(retained.findings(None).iter().all(|finding| finding.finding.rule != "echo"));
    retained.configure(full).unwrap();
    assert_fresh(&mut retained);
}

#[test]
fn agreement_agrees_through_modifiers_and_leaves_ambiguous_readings_open() {
    let text = concat!(
        "The keys to the cabinet is missing. The girl who doesn't annoy the adults works here. ",
        "The locks that the caretaker checked is rusty. I insist that he stay. ",
        "The students who is interested can apply. The team are here. If I were there, I would wait. ",
        "They has a plan. Pat put her feet down. There was no discounts available. How are you? ",
        "The trainees aren’t ready. The trainer aren’t ready. A new gold watch. The wind may howl."
    );
    let mut analyzer = engine(text, Format::Plain);
    analyzer.configure(AnalysisConfig { diagnostics: vec![Diagnostic::Agreement], ..Default::default() }).unwrap();
    finish(&mut analyzer);
    let results = analyzer.findings(None);
    let evidence: Vec<_> = results
        .iter()
        .map(|f| {
            (
                analyzer.document().text(f.finding.span),
                f.replacement.as_deref().unwrap(),
                analyzer.document().text(f.related.unwrap()),
            )
        })
        .collect();
    assert_eq!(
        evidence,
        [
            ("is", "are", "keys"),
            ("is", "are", "locks"),
            ("is", "are", "students"),
            ("has", "have", "They"),
            ("was", "were", "discounts"),
            ("aren’t", "isn’t", "trainer"),
        ]
    );
}

#[test]
fn agreement_leaves_literary_syntax_alone() {
    for text in [
        "A strong smell of tobacco rose from the boards.",
        "The room was like a lifeless desert.",
        "He cast a glance at the door, with a cheerful grin.",
        "It was, as it were, a kind of holiday.",
        "She spoke as though he were a child.",
        "The living are many and the dead are more.",
        "Joe and my sister were in the kitchen.",
        "There were pride, valour, and strength in the man.",
        "Ye are late tonight.",
        "She took _such_ interest in it.",
        "His curly mouth spread in a cheerful grin.",
        "He emitted a low, long laugh.",
        "He supported the captain, one as pale as the other.",
        "Bad work like this dispelled his mildness.",
        "Two men stood by the gate, holding it open.",
        "He flung back that offer of theirs.",
        "How much money do we need?",
        "We found that in those regions elephants are numerous.",
        "One of the others who was nearest the door leaped up.",
        "He felt the influence of the arts which makes hardship picturesque.",
        "A knowledge of his career having come to their ears, they left.",
        "Everybody present, except the prisoner, looked up.",
        "There was no young Mrs. Martin.",
        "Every stride of the horses and every turn of the wheels was a torment.",
        "Setting sail to the rising wind, the lonely boat was swiftly drawn away.",
        "We can do things today that were impossible then.",
        "They were rebuilding America, one city block at a time.",
        "New text scrolled across the television screen, full of errors.",
        "The fall damage from my time on the mountain was gone.",
        "The delivery man outfit he was dressed in showed the holes.",
        "He was working on a teleportation spell, and he vanished.",
        "Cancer stem cells have been found.",
        "Attention span of a gnat, apparently.",
        "He spurned their suggestion that he become an attorney.",
        "Their spacecraft extend beyond the third dimension.",
        "A career of making people laugh is hard.",
        "He brought the knife down, cutting open my face.",
        "The son of a king and a queen is here.",
        "My breakfast of freshly cooked bacon and eggs was still steaming.",
        "Dreams, so vivid it felt like they weren't just actual life.",
        "If there was they might have stopped me.",
        "Cut it close at the end.",
        "His eyes saw everything clearly yet were hazy.",
        "He was the scientist who helped launch the robots.",
        "I remember feeling relief wash over me.",
        "Inside there were hundreds of insects.",
        "Even shaking hands is impossible now.",
        "All the events that happened in my life that were too good to be true scared me.",
        "The handcuffs were too tight.",
        "My brother quit last year.",
        "The station broadcast the warning twice.",
        "I like computer games.",
        "I like playing games.",
        "The valley is alive with the waves of wind that tear across the canopies.",
        "He told tales of his cruelty, that were circulated about him.",
        "There were a dozen different dishes.",
        "In case it were deformed, she looked away.",
        "Standing on this were the shapes of the harpooneers.",
        "To point out other people's errors was a duty.",
        "When I looked round, there was Hands, already near me.",
        "He seemed to feel her voice touch his ear.",
        "They watched event rush on event.",
        "This pale young gentleman quickly left.",
    ] {
        let mut analyzer = agreement_engine(text, Format::Plain);
        finish(&mut analyzer);
        assert!(analyzer.findings(None).is_empty(), "{text}: {:?}", normalized(&analyzer));
    }
    for text in [
        "The old man enjoy his tea.",
        "The teachers in the school was tired.",
        "My sister were tired.",
        "The box of nails were heavy.",
        "The restaurants that attracts them are new.",
        "The man that were here is gone.",
        "At the party the boy were the loudest.",
        "In our school the teacher have a car.",
        "Everything were the same.",
        "To my surprise, the boys was gone.",
        "There were a great man in the village.",
        "The film that we saw make me laugh.",
        "There were a man at the door.",
        "Near the river the dog were barking.",
        "She saw that the dog bark at him.",
        "I think it work well.",
        "The money do not matter.",
        "Public transport pollute less than cars.",
        "His victim lie still.",
        "The boy flirt.",
        "He still throw the ball.",
        "A spotlight worry Jason.",
    ] {
        let mut analyzer = agreement_engine(text, Format::Plain);
        finish(&mut analyzer);
        assert_eq!(analyzer.findings(None).len(), 1, "{text}");
    }
}

#[test]
fn agreement_quote_context_converges_and_relocates_later_findings() {
    let text = "“That was yesterday.\n\nThe keys to the cabinet is missing.\n\n“See for yourself.”\n\n🗝 The locks by the door is rusty.";
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Agreement], ..Default::default() };
    let mut analyzer = AnalysisEngine::new("quotes", text, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
    finish(&mut analyzer);
    let initial = analyzer.findings(None);
    assert_eq!(initial.len(), 1);
    let id = initial[0].id;
    let delta = analyzer.replace(analyzer.revision(), Span::new(0, '“'.len_utf8()), "").unwrap();
    assert!(!delta.removed.contains(&id));
    finish(&mut analyzer);
    let findings = analyzer.findings(None);
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[1].id, id);
    assert_eq!(analyzer.document().text(findings[1].related.unwrap()), "locks");
    let inserted = findings[0].id;
    let delta = analyzer.replace(analyzer.revision(), Span::new(0, 0), "“").unwrap();
    assert!(delta.removed.contains(&inserted));
    assert!(!delta.removed.contains(&id));
    finish(&mut analyzer);
    assert_eq!(analyzer.findings(None)[0].id, id);
    analyzer.configure(AnalysisConfig { agreement_in_quotes: true, ..config }).unwrap();
    finish(&mut analyzer);
    assert_eq!(analyzer.findings(None).len(), 2);
}

#[test]
fn agreement_editing_cue_and_quoted_markup_updates_scope() {
    for (format, text, marker, replacement) in [
        (Format::Markdown, "> The keys is missing.\n\nThe locks is rusty.", "> ", ""),
        (Format::Fountain, "MARA\nThe keys is missing.\n\nThe locks is rusty.", "MARA", "= note"),
    ] {
        let mut analyzer = agreement_engine(text, format);
        finish(&mut analyzer);
        let initial = analyzer.findings(None);
        assert_eq!(initial.len(), 1);
        assert_eq!(analyzer.document().text(initial[0].related.unwrap()), "locks");
        analyzer.replace(analyzer.revision(), Span::new(0, marker.len()), replacement).unwrap();
        finish(&mut analyzer);
        let findings = analyzer.findings(None);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[1].id, initial[0].id);
        assert_eq!(analyzer.document().text(findings[0].related.unwrap()), "keys");
    }
}

#[test]
fn internal_fountain_edit_preserves_speech_ranges_and_uses_the_local_path() {
    let text =
        "INT. STUDY - NIGHT\n\nMARA\nThe keys is missing.\n\nMARA\nThe doors are locked.\n\nThe locks is rusted.";
    let mut doc = Document::mechanical("scene", text, Format::Fountain);
    let start = text.find("keys").unwrap();
    let work = doc.replace(Span::new(start, start + 4), "clé").unwrap();
    let fresh = Document::mechanical("scene", &doc.source, Format::Fountain);
    assert_eq!(doc.dialogue, fresh.dialogue);
    assert_eq!(doc.prose, fresh.prose);
    assert_eq!(doc.word_count(), fresh.word_count());
    assert!(work.rescanned_bytes < text.len());
}

#[test]
fn agreement_keeps_quote_delimiters_in_paragraphs_without_words() {
    let text = "Narration.\n\n“\n\nThe hinges is loose.\n\n”\n\nThe doors is open.";
    let mut analyzer = agreement_engine(text, Format::Plain);
    finish(&mut analyzer);
    assert_eq!(analyzer.findings(None).len(), 1);
    let close = text.find('”').unwrap();
    let delta = analyzer.replace(analyzer.revision(), Span::new(close, close + '”'.len_utf8()), "").unwrap();
    assert_eq!(delta.removed.len(), 1);
    finish(&mut analyzer);
    assert!(analyzer.findings(None).is_empty());
    assert_fresh(&mut analyzer);
}

#[test]
fn agreement_checks_that_the_target_is_a_finite_verb() {
    let text = concat!(
        "Do not hesitate to call. A phone call in time for an ambulance can save a life. ",
        "The bus stop you should get off at is by the school. Lots of books, papers. ",
        "I prepared a report for the students who want to apply. ",
        "There are some well - known bands playing tonight. The keys to the cabinet is missing."
    );
    let mut analyzer = agreement_engine(text, Format::Plain);
    finish(&mut analyzer);
    let findings = analyzer.findings(None);
    assert_eq!(findings.len(), 1);
    assert_eq!(analyzer.document().text(findings[0].related.unwrap()), "keys");
    assert_eq!(findings[0].replacement.as_deref(), Some("are"));
}

#[test]
fn agreement_competing_actions_follow_cumulative_edits() {
    use bluepencil::AgreementStrategy::Selective;
    use bluepencil::engine::{AgreementNumber, AgreementOutcome, AgreementRelation, AgreementRole};

    let text = "🗝 The keys, along with the map, was missing.\n\nShe watch him.\n\nI wish she were here.";
    let mut retained = AnalysisEngine::new(
        "interpretations",
        text,
        Format::Plain,
        AnalysisConfig {
            diagnostics: vec![Diagnostic::Agreement],
            agreement_strategy: Selective,
            ..Default::default()
        },
        Lexicons::shared(),
    )
    .unwrap();
    finish(&mut retained);
    let initial = retained.findings(None);
    assert_eq!(initial.len(), 2);
    let was = initial[0].finding.span;
    let explanation = retained.explain_agreement(0, was.start).unwrap().unwrap();
    assert_eq!(explanation.span, was);
    assert_eq!(explanation.outcome, AgreementOutcome::Repair);
    assert_eq!(retained.document().text(was), "was");
    let subject = explanation.readings[0].subject.unwrap();
    assert_eq!(subject.relation, AgreementRelation::Interrupted);
    assert_eq!(subject.number, AgreementNumber::Plural);
    assert_eq!(retained.document().text(subject.span), "keys");
    assert!(explanation.readings.iter().any(|r| r.replacement.is_none()));
    assert!(retained.explain_agreement(0, 1).is_err());
    let tail = retained.document().source.rfind("were").unwrap();
    let wish = retained.explain_agreement(0, tail).unwrap().unwrap();
    assert_eq!(wish.outcome, AgreementOutcome::Keep);
    assert_eq!(wish.readings[0].role, AgreementRole::Irrealis);

    let mut state = initial.iter().cloned().map(|f| (f.id, f)).collect();
    for (needle, replacement) in
        [("keys", "key"), ("map", "maps"), ("She", "Her"), (" him", " is broken"), ("wish", "know")]
    {
        let at = retained.document().source.find(needle).unwrap();
        let revision = retained.revision();
        apply(&mut state, retained.replace(revision, Span::new(at, at + needle.len()), replacement).unwrap());
        assert!(retained.explain_agreement(revision, 0).is_err());
        assert!(retained.apply_agreement(revision, initial[0].id).is_err());
        let canceled = CancellationToken::default();
        canceled.cancel();
        let delta = retained.advance(usize::MAX, &canceled);
        assert!(delta.cancelled && delta.added.is_empty());
        apply(&mut state, delta);
        while retained.pending() != 0 {
            apply(&mut state, retained.advance(1, &CancellationToken::default()));
        }
        assert_fresh(&mut retained);
        let actual: BTreeMap<_, _> = retained.findings(None).into_iter().map(|f| (f.id, f)).collect();
        let bytes = &retained.document().source;
        for (&id, projected) in &state {
            let fresh = &actual[&id];
            assert_eq!((projected.finding.span, projected.related), (fresh.finding.span, fresh.related));
            assert!(bytes.get(fresh.finding.span.start..fresh.finding.span.end).is_some());
            assert!(fresh.related.is_some_and(|s| bytes.get(s.start..s.end).is_some()));
        }
        assert_eq!(state.len(), actual.len());
    }
    let only = retained.findings(None);
    assert_eq!(only.len(), 1);
    let revision = retained.revision();
    assert!(retained.apply_agreement(revision, initial[0].id).is_err());
    let delta = retained.apply_agreement(revision, only[0].id).unwrap();
    assert!(delta.removed.contains(&only[0].id));
    assert!(retained.document().source.ends_with("I know she was here."));
    finish(&mut retained);
    assert!(retained.findings(None).is_empty());
}

#[test]
fn agreement_minimum_margin_is_inclusive_and_reconfiguration_withdraws_repairs() {
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Agreement],
        agreement_strategy: bluepencil::AgreementStrategy::Lattice,
        agreement_min_margin: 8,
        ..Default::default()
    };
    let mut retained =
        AnalysisEngine::new("margin", "Why is the doors locked?", Format::Plain, config.clone(), Lexicons::shared())
            .unwrap();
    for (margin, count) in [(8, 1), (9, 1), (10, 0)] {
        retained.configure(AnalysisConfig { agreement_min_margin: margin, ..config.clone() }).unwrap();
        finish(&mut retained);
        assert_eq!(retained.findings(None).len(), count);
    }
    let revision = retained.revision();
    let invalid = AnalysisConfig { agreement_min_margin: 33, ..config };
    assert!(retained.configure(invalid).is_err());
    assert_eq!(retained.revision(), revision);
    assert_eq!(retained.config().agreement_min_margin, 10);
}

#[test]
fn default_agreement_preserves_finite_readings_in_modified_and_relative_clauses() {
    let text = concat!(
        "The keys stored in the safe was rusted. The key stored in the safes was rusted. ",
        "A chef that try new tastes will learn. A chef that tries new tastes will learn."
    );
    let mut engine = agreement_engine(text, Format::Plain);
    finish(&mut engine);
    let doc = engine.document();
    let findings = engine.findings(None);
    let readings: Vec<_> = findings
        .iter()
        .map(|f| (doc.text(f.finding.span), doc.text(f.related.unwrap()), f.replacement.as_deref().unwrap()))
        .collect();
    assert_eq!(readings, [("was", "keys", "were"), ("try", "chef", "tries")]);
}

#[test]
fn agreement_quantity_evidence_stays_within_the_sentence() {
    let text = "The year is 2024.\n\nYears is passing.\n\n12 years is a long wait.";
    let mut engine = agreement_engine(text, Format::Plain);
    finish(&mut engine);
    let findings = engine.findings(None);
    assert_eq!(findings.len(), 1);
    assert_eq!(engine.document().text(findings[0].related.unwrap()), "Years");
    let at = text.find("2024").unwrap();
    let change = engine.replace(engine.revision(), Span::new(at, at + 4), "late").unwrap();
    assert!(!change.removed.contains(&findings[0].id));
    let mut fresh = AnalysisEngine::new(
        "quantity",
        engine.document().source.as_str(),
        Format::Plain,
        engine.config().clone(),
        Lexicons::shared(),
    )
    .unwrap();
    finish(&mut engine);
    finish(&mut fresh);
    assert_eq!(normalized(&engine), normalized(&fresh));
    assert_eq!(engine.findings(None)[0].id, findings[0].id);
}

#[test]
fn usage_rechecks_counts_after_an_edit_elsewhere() {
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Usage], ..Default::default() };
    let mut doc =
        AnalysisEngine::new("t", "Two dogs.\n\nIts for me. I saw 3 cats.", Format::Plain, config, Lexicons::shared())
            .unwrap();
    finish(&mut doc);
    let rules = |engine: &AnalysisEngine| engine.findings(None).into_iter().map(|f| f.finding.rule).collect::<Vec<_>>();
    assert_eq!(rules(&doc), ["homonym"]);
    doc.replace(doc.revision(), Span::new(0, 0), "Four birds. ").unwrap();
    assert_matches_fresh(&mut doc);
    assert_eq!(rules(&doc), ["homonym", "numeral"]);
}

#[test]
fn a_diagnostic_reports_only_the_rules_it_names() {
    let quoted = "“Stop,” she exclaimed. “No,” he shrugged. “Wait,” she said softly.\n\n";
    let run = "She really walked very slowly to the door. She felt the door was locked by the guard. \
               She had to make a decision at the end of the day. The men was late.\n\n";
    let source = format!("{quoted}{}", run.repeat(4));
    let mut seen = std::collections::HashSet::new();
    for diagnostic in Diagnostic::ALL {
        let config = AnalysisConfig { diagnostics: vec![diagnostic], long_sentence: 5, ..Default::default() };
        let mut engine = AnalysisEngine::new("t", source.as_str(), Format::Plain, config, Lexicons::shared()).unwrap();
        while engine.pending() > 0 {
            engine.advance(usize::MAX, &CancellationToken::default());
        }
        for found in engine.findings(None) {
            assert!(diagnostic.rules().contains(&found.finding.rule), "{diagnostic:?} reported {}", found.finding.rule);
            seen.insert(diagnostic);
        }
    }
    assert!(seen.len() >= 8, "{seen:?}");
}

#[test]
fn habits_follow_edits_and_match_a_fresh_count() {
    let filler = "The man walked to the door and opened it and sat by the road. ".repeat(40);
    let text = format!(
        "She spoke dryly to him at Fernly Park.\n\n{filler}\n\nHe answered dryly. “Actually,” she said, “I actually \
         do.” He actually left.\n\n{filler}\n\nThey laughed dryly. \
         Fernly was home. Fernly was far. Fernly was cold. Fernly was old. Fernly was his. He knew Fernly and Fernly \
         and Fernly and Fernly and Fernly. Dryly, he left."
    );
    let habits = |engine: &AnalysisEngine| -> Vec<(String, Span)> {
        let found = engine.findings(None).into_iter().filter(|f| f.finding.rule == "habit");
        found.map(|f| (f.finding.message, f.finding.span)).collect()
    };
    let mut engine = engine(&text, Format::Plain);
    finish(&mut engine);
    assert_eq!(habits(&engine), [], "four uses are not a habit");

    // A fifth use before the others, then a quotation mark that changes what the hedge rules read.
    for (at, replacement) in [(0, "“Well,” he said dryly. "), (0, "“"), (text.len() / 2, " dryly ")] {
        let at = (at..).find(|&at| engine.document().source.is_char_boundary(at)).unwrap();
        engine.replace(engine.revision(), Span::new(at, at), replacement).unwrap();
        assert_fresh(&mut engine);
        let batch = bluepencil::analysis::habits::find(engine.document(), &Lexicons::shared());
        let batch: Vec<_> = batch.into_iter().map(|f| (f.message, f.span)).collect();
        assert_eq!(habits(&engine), batch);
        assert_eq!(batch.len(), 1, "a name is not a habit: {batch:?}");
        assert!(batch[0].0.starts_with("\"dryly\" appears "), "{batch:?}");
    }

    // Without the adverb rule there is nothing to count.
    let all = engine.config().clone();
    let mut fewer = all.clone();
    fewer.diagnostics.retain(|d| *d != Diagnostic::Adverbs);
    for (config, expected) in [(fewer, 0), (AnalysisConfig { depth: Depth::Local, ..all.clone() }, 0), (all, 1)] {
        engine.configure(config).unwrap();
        finish(&mut engine);
        assert_eq!(habits(&engine).len(), expected);
    }
}

#[test]
fn a_phrase_that_starts_with_i_is_not_a_name() {
    let filler = "The man walked to the door and opened it and sat by the road. ".repeat(80);
    let text = format!("{filler}{}", "He was late and I\nsuppose he was cold. ".repeat(6));
    let doc = Document::mechanical("t", text, Format::Plain);
    let found = bluepencil::analysis::habits::find(&doc, &Lexicons::shared());
    assert!(found.iter().any(|f| f.message.starts_with("\"i suppose\" appears 6 times")), "{found:?}");
}

#[test]
fn a_word_the_writer_lists_has_no_limit_to_pass() {
    let text = "The man walked to the door and opened it and sat by the road. ".repeat(100);
    let mut lex = Lexicons::default();
    lex.filter.extend(["door"]).unwrap();
    let doc = Document::mechanical("t", text, Format::Plain);
    assert!(bluepencil::analysis::habits::find(&doc, &lex).is_empty());
}

#[cfg(feature = "graph")]
#[test]
fn changing_the_cast_reads_evidence_again_and_matches_fresh() {
    let text = "“Come here, Lizzy,” said Jane. Then Lizzy went out to the yard.\n\n“Later,” said Lizzy.";
    let mut e = engine(text, Format::Plain);
    finish(&mut e);
    let lizzy =
        bluepencil::Character { name: "Elizabeth Bennet".into(), aliases: vec!["Lizzy".into()], narrator: false };
    let cast = bluepencil::Cast { characters: vec![lizzy], complete: true };
    e.configure(AnalysisConfig { cast, ..e.config().clone() }).unwrap();
    assert!(!e.document().has_evidence(), "evidence read without the cast was kept");
    assert_fresh(&mut e);
}

#[test]
fn rules_the_language_lacks_stay_unassessed_and_return_with_english() {
    let text = "A lantern glowed. She grabbed the lantern and moved slowly.";
    let mut e = engine(text, Format::Plain);
    finish(&mut e);
    assert!(e.findings(None).iter().any(|f| f.finding.rule == "echo"));
    let english = e.config().clone();
    let style = [Diagnostic::Rhythm, Diagnostic::Starters];
    let prose = [Diagnostic::Rhythm, Diagnostic::Starters, Diagnostic::Echoes, Diagnostic::Repetition];
    for (language, assessed) in [("es-419", &prose[..]), ("tr", &style[..]), ("zh-Hant", &[])] {
        e.configure(AnalysisConfig { language: language.into(), ..english.clone() }).unwrap();
        finish(&mut e);
        for status in e.status() {
            let expected =
                if assessed.contains(&status.diagnostic) { Assessment::Finalized } else { Assessment::Unassessed };
            assert_eq!(status.assessment, expected, "{language} {:?}", status.diagnostic);
        }
        let rules = assessed.iter().flat_map(|d| d.rules()).copied().collect::<Vec<_>>();
        assert!(e.findings(None).iter().all(|f| rules.contains(&f.finding.rule)), "{language}");
    }
    assert!(e.configure(AnalysisConfig { language: "e".into(), ..english.clone() }).is_err());
    e.configure(english).unwrap();
    assert_fresh(&mut e);
}

const SPANISH: &str = "Ella dijo que la casa de la abuela era el hogar de la familia, y que la luz de la linterna \
    mostraba que la puerta de la entrada estaba en la sombra de la pared. Entonces que la linterna se apagó.";
const GERMAN: &str = "Er sagte, dass der Weg der Familie und die Tür der Küche und die Zeit der Nacht der Mann und \
    die Frau sei. Sie flüsterte, und danach flüsterte der Wind.";

fn echo_and_repeat_words(e: &AnalysisEngine) -> Vec<String> {
    e.findings(None)
        .into_iter()
        .filter(|f| f.finding.rule == "echo" || f.finding.rule == "repeated-phrase")
        .map(|f| f.finding.message)
        .collect()
}

#[test]
fn function_words_do_not_echo_or_repeat_in_languages_with_stop_words() {
    for (language, text, content) in [("es", SPANISH, "linterna"), ("de", GERMAN, "flüster")] {
        let config = AnalysisConfig { language: language.into(), ..Default::default() };
        let mut e = AnalysisEngine::new("test", text, Format::Plain, config.clone(), Lexicons::default()).unwrap();
        finish(&mut e);
        let found = echo_and_repeat_words(&e);
        assert!(found.iter().any(|m| m.starts_with("echo") && m.contains(content)), "{language}: {found:?}");
        assert!(found.iter().all(|m| m.contains(content)), "{language}: {found:?}");
        let english = AnalysisConfig { language: "en".into(), ..config.clone() };
        e.configure(english).unwrap();
        finish(&mut e);
        let _ = assert_matches_fresh(&mut e);
        assert!(echo_and_repeat_words(&e).iter().any(|m| m.contains(content)), "{language} read as English");
        e.configure(config).unwrap();
        let _ = assert_matches_fresh(&mut e);
        assert!(echo_and_repeat_words(&e).iter().all(|m| m.contains(content)), "{language}");
    }
}

#[cfg(feature = "graph")]
#[test]
fn german_nouns_echo_once_the_german_reader_keeps_them_out_of_the_names() {
    let text = "Anna öffnete die Tür und trat in das Haus. Das Haus war still, und Anna wartete.";
    let echoes = |e: &AnalysisEngine, word: &str| echo_and_repeat_words(e).iter().any(|m| m.contains(word));
    let config = AnalysisConfig { language: "de".into(), ..Default::default() };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, config.clone(), Lexicons::default()).unwrap();
    finish(&mut e);
    assert!(echoes(&e, "haus") && !echoes(&e, "anna"), "{:?}", echo_and_repeat_words(&e));
    e.configure(AnalysisConfig { language: "en".into(), ..config.clone() }).unwrap();
    finish(&mut e);
    let _ = assert_matches_fresh(&mut e);
    assert!(!echoes(&e, "haus"), "the English reader takes a capitalized noun for a name");
    e.configure(config).unwrap();
    finish(&mut e);
    let _ = assert_matches_fresh(&mut e);
    assert!(echoes(&e, "haus"), "{:?}", echo_and_repeat_words(&e));
}

#[test]
fn an_elided_article_does_not_hide_an_echo() {
    for (language, text, content) in [
        ("fr", "Un homme entra dans la salle. Elle regarda l\u{2019}homme.", "homm"),
        ("it", "Un anno passò in fretta. Alla fine dell'anno partì.", "anno"),
    ] {
        let config = AnalysisConfig { language: language.into(), ..Default::default() };
        let mut e = AnalysisEngine::new("test", text, Format::Plain, config, Lexicons::default()).unwrap();
        finish(&mut e);
        let found = echo_and_repeat_words(&e);
        assert!(found.iter().any(|m| m.starts_with("echo") && m.contains(content)), "{language}: {found:?}");
    }
}

#[test]
fn author_stop_words_still_apply_in_another_language() {
    let mut lex = Lexicons::default();
    lex.stopwords.extend(["linterna"]);
    let config = AnalysisConfig { language: "es".into(), ..Default::default() };
    let mut e = AnalysisEngine::new("test", SPANISH, Format::Plain, config, lex).unwrap();
    finish(&mut e);
    assert!(echo_and_repeat_words(&e).is_empty(), "{:?}", echo_and_repeat_words(&e));
}

#[test]
fn viewport_tracks_unicode_edits_and_empty_selections_have_no_findings() {
    use bluepencil::MeasurementRequest;

    let source = "A.\n\nShe moved slowly.";
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs],
        visible: Some(Span::new(4, source.len())),
        ..Default::default()
    };
    let mut engine = AnalysisEngine::new("view", source, Format::Plain, config, Lexicons::shared()).unwrap();
    engine.replace(0, Span::new(0, 1), "🕯").unwrap();
    assert_matches_fresh(&mut engine);
    assert_eq!(engine.config().visible.unwrap().slice(&engine.document().source), "She moved slowly.");
    let word = engine.findings(None)[0].finding.span;
    let point = word.start + 2;
    let request = MeasurementRequest { range: Some(Span::new(point, point)), findings: true, ..Default::default() };
    let empty = engine.selected_measurements(&request).unwrap();
    assert_eq!(empty.counts.words, 0);
    assert!(empty.findings.unwrap().is_empty());
    let end = engine.document().source.len();
    engine.replace(1, Span::new(0, end), "📚").unwrap();
    assert_eq!(engine.config().visible, Some(Span::new(0, "📚".len())));
    assert_matches_fresh(&mut engine);
}

#[test]
fn cached_measurements_and_selected_ranges_match_fresh_after_moves_and_undo() {
    use bluepencil::{MeasurementRequest, analysis::readability::ReadabilityMethod};
    let start = "🌊 À bientôt.\n\n";
    let a = "The intricate mechanism turned. ".repeat(15);
    let b = "Something extraordinary happened. ".repeat(16);
    let original = format!("{start}{a}\n\n{b}");
    let moved = format!("{start}{b}\n\n{a}");
    let config = AnalysisConfig {
        extract_evidence: false,
        diagnostics: vec![Diagnostic::Repetition],
        repeat_min: 2,
        repeat_max: 4,
        ..Default::default()
    };
    let new = |source: &str| {
        AnalysisEngine::new("selection", source, Format::Plain, config.clone(), Lexicons::shared()).unwrap()
    };
    let mut e = new(&original);
    let mut request = MeasurementRequest {
        words: true,
        sentences: true,
        paragraphs: true,
        editor: true,
        rhythm: true,
        repetition: true,
        lens_echoes: true,
        nearby_window: Some(50),
        ..Default::default()
    };
    assert_eq!(e.selected_measurements(&request).unwrap().repetition_status, Some(Assessment::Incomplete));
    for source in [&original, &moved, &original] {
        e.replace(e.revision(), Span::new(0, e.document().source.len()), source).unwrap();
        finish(&mut e);
        let mut fresh = new(source);
        finish(&mut fresh);
        for method in [ReadabilityMethod::BluePencil, ReadabilityMethod::Lens] {
            request.readability = Some(method);
            request.range = None;
            let current = e.selected_measurements(&request).unwrap();
            let mut expected = fresh.selected_measurements(&request).unwrap();
            expected.revision = current.revision;
            expected.sequence = current.sequence;
            #[cfg(feature = "graph")]
            {
                expected.graph_stamp = current.graph_stamp;
            }
            assert_eq!(serde_json::to_value(&current).unwrap(), serde_json::to_value(expected).unwrap());
            assert_eq!(current.repetition_status, Some(Assessment::Finalized));
            request.range = Some(Span::new(start.len(), source.len()));
            let excerpt = e.selected_measurements(&request).unwrap();
            let read = excerpt.readability.as_ref().unwrap();
            assert_eq!(excerpt.words.as_ref().unwrap().len(), read.totals.words);
            assert_eq!(excerpt.sentences.as_ref().unwrap().len(), read.totals.sentences);
            assert_eq!(read.smog.sampled_sentences.len(), 30);
            assert_eq!(read.smog.sampled_sentences[0].start, start.len());
            assert_eq!(read.smog.eligible_sentence_count, 31);
            for span in excerpt
                .sentences
                .iter()
                .flatten()
                .chain(excerpt.words.iter().flatten())
                .chain(excerpt.paragraphs.iter().flatten())
                .chain(&read.smog.sampled_sentences)
                .chain(excerpt.lens_echoes.iter().flatten().flat_map(|echo| echo.spans.iter().chain([&echo.context])))
                .chain(excerpt.repetition.iter().flatten().flat_map(|r| &r.spans))
                .chain(excerpt.rhythm.iter().flat_map(|r| r.findings.iter().map(|f| &f.span)))
            {
                assert!(excerpt.range.contains(*span));
                assert!(!span.slice(source).trim().is_empty());
            }
        }
    }
    assert_eq!(e.counters().evidence_extractions, 0);
    for invalid in [Span::new(1, 4), Span::new(0, usize::MAX), Span { start: 4, end: 0 }] {
        request.range = Some(invalid);
        assert!(e.selected_measurements(&request).is_err());
    }
}

#[test]
fn explicit_blocks_preserve_hard_breaks_and_rebase_after_edits() {
    use bluepencil::MeasurementRequest;
    let text = "A letter\ncontinued here.\n她说「请来。」\nA last line.";
    let middle = text.find('她').unwrap();
    let last = text.find("A last").unwrap();
    let config = AnalysisConfig { extract_evidence: false, diagnostics: Vec::new(), ..Default::default() };
    let new = |text: &str, starts: Vec<usize>| {
        AnalysisEngine::with_blocks("blocks", text.to_owned(), starts, config.clone(), Lexicons::shared()).unwrap()
    };
    let mut e = new(text, vec![middle, last]);
    let request = MeasurementRequest { editor: true, paragraphs: true, sentences: true, ..Default::default() };
    let first = e.selected_measurements(&request).unwrap();
    assert_eq!(first.editor.unwrap().paragraphs, 3);
    assert_eq!(first.editor.unwrap().dialogue_words, 2);
    assert_eq!(first.paragraphs.unwrap()[0].slice(text), "A letter\ncontinued here.");
    for (span, replacement) in
        [(Span::new(0, 1), "Another"), (Span::new(middle + 5, middle + 6), " "), (Span::new(0, 0), "🦊\n")]
    {
        e.replace(e.revision(), span, replacement).unwrap();
        let source = &e.document().source;
        let starts: Vec<_> = ["她", "A last"]
            .into_iter()
            .filter_map(|s| source.find(s))
            .filter(|at| source[..*at].ends_with('\n'))
            .collect();
        assert_eq!(e.document().editor_breaks(), Some(starts.as_slice()));
        let direct = new(source, starts);
        let actual = e.selected_measurements(&request).unwrap();
        let expected = direct.selected_measurements(&request).unwrap();
        assert_eq!(actual.editor, expected.editor);
        assert_eq!(actual.paragraphs, expected.paragraphs);
        assert_eq!(actual.sentences, expected.sentences);
    }
    let text = "Café\n\nSecond line.\nLast.";
    let split = text.find("Second").unwrap();
    let last = text.find("Last").unwrap();
    let mut e = new(text, vec![last]);
    let first = e.selected_measurements(&request).unwrap();
    assert_eq!(first.editor.unwrap().paragraphs, 2);
    assert_eq!(first.paragraphs.unwrap()[0].slice(text), "Café\n\nSecond line.");
    let span = Span::new(split - 1, split);
    for invalid in [&[0][..], &[2], &[1, 1], &[usize::MAX]] {
        assert!(e.replace_blocks(0, span, "\n", invalid).is_err());
    }
    assert_eq!(e.revision(), 0);
    assert_eq!(e.replace_blocks(0, span, "\n", &[1]).unwrap().revision, 1);
    assert_eq!(e.document().source, text);
    assert_eq!(e.document().editor_breaks(), Some(&[split, last][..]));
    assert_eq!(e.replace_blocks(1, span, "\n", &[1]).unwrap().revision, 1);
    assert!(e.replace_blocks(0, span, "\n", &[]).is_err());
    let established = new(text, vec![split, last]).selected_measurements(&request).unwrap();
    let got = e.selected_measurements(&request).unwrap();
    assert_eq!(got.editor, established.editor);
    assert_eq!(got.paragraphs, established.paragraphs);
    e.replace_blocks(1, span, "\n雪。\n", &[1, 8]).unwrap();
    let source = &e.document().source;
    let starts = ["雪", "Second", "Last"].map(|s| source.find(s).unwrap()).to_vec();
    let fresh = new(source, starts).selected_measurements(&request).unwrap();
    let got = e.selected_measurements(&request).unwrap();
    assert_eq!(got.editor, fresh.editor);
    assert_eq!(got.sentences, fresh.sentences);
    assert_eq!(got.paragraphs, fresh.paragraphs);
}

#[test]
fn repeated_editor_splits_and_joins_match_fresh_blocks_and_cached_totals() {
    use bluepencil::{MeasurementRequest, analysis::readability::ReadabilityMethod};

    // Keep separators distinct from hard breaks in the reference text.
    let project = |text: &str| {
        let starts = text.match_indices('|').map(|(at, _)| at + 1).collect::<Vec<_>>();
        (text.replace('|', "\n"), starts)
    };
    let fresh = |text: &str| {
        let (source, starts) = project(text);
        let config = AnalysisConfig {
            extract_evidence: false,
            diagnostics: vec![Diagnostic::Agreement, Diagnostic::Repetition],
            ..Default::default()
        };
        AnalysisEngine::with_blocks("editor", source, starts, config, Lexicons::shared()).unwrap()
    };
    let mut text = String::from("|“The cats is here.||He said,\n‘雪。’|”|A final line.|");
    let mut engine = fresh(&text);
    let mut random = 27u64;
    for step in 0..96 {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let boundaries: Vec<_> = text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
        let first = random as usize % boundaries.len();
        let last = (first + step % 8).min(boundaries.len() - 1);
        let span = Span::new(boundaries[first], boundaries[last]);
        let edit = ["|", "", "\n", "🌊|", "  ”|", "||", "猫。\n", "“Go now.", "They is here.|"][step % 9];
        let (source, starts) = project(edit);
        text.replace_range(span.start..span.end, edit);
        engine.replace_blocks(engine.revision(), span, &source, &starts).unwrap();
        let mut direct = fresh(&text);
        finish(&mut engine);
        finish(&mut direct);
        assert_eq!(engine.document().editor_breaks(), direct.document().editor_breaks());
        assert_eq!(normalized(&engine), normalized(&direct));
        for method in [ReadabilityMethod::BluePencil, ReadabilityMethod::Lens] {
            let request = MeasurementRequest {
                editor: true,
                sentences: true,
                paragraphs: true,
                readability: Some(method),
                ..Default::default()
            };
            let actual = engine.selected_measurements(&request).unwrap();
            let expected = direct.selected_measurements(&request).unwrap();
            assert_eq!(actual.paragraphs, expected.paragraphs);
            assert_eq!(actual.sentences, expected.sentences);
            assert_eq!(actual.editor, expected.editor);
            assert_eq!(actual.readability, expected.readability);
        }
    }
}

#[test]
fn local_spelling_needs_no_reader_and_respects_dictionary_language_and_cancellation() {
    use bluepencil::analysis::grammar::{FindingKind, Selection};
    let text = "😀 They recieved it. She held the the letter.";
    let config = AnalysisConfig { diagnostics: Vec::new(), ..Default::default() };
    let mut e = AnalysisEngine::new("words", text, Format::Plain, config, Lexicons::shared()).unwrap();
    let token = CancellationToken::default();
    let selection = Selection::default();
    let (typos, clipped) = e.grammar(1, &selection, None, &token).unwrap();
    assert!(clipped);
    assert_eq!(typos[0].span.slice(text), "recieved");
    assert_eq!(typos[0].replacements[0], "received");
    let muted = Selection { dictionary: std::sync::Arc::new(["recieved".to_owned()].into()), ..selection.clone() };
    let (doubles, clipped) = e.grammar(2, &muted, None, &token).unwrap();
    assert!(!clipped);
    assert_eq!(doubles.iter().map(|f| f.kind).collect::<Vec<_>>(), [FindingKind::Repetition]);
    e.configure(AnalysisConfig { language: "zh-Hant".into(), ..e.config().clone() }).unwrap();
    assert!(e.grammar(2, &selection, None, &token).is_err());
    let localized = Selection { spelling: false, ..selection };
    assert!(e.grammar(2, &localized, None, &token).is_err());
    assert!(e.grammar(2, &localized, Some(&[]), &token).unwrap().0.is_empty());
    assert!(e.measurements(true).readability.is_none());
    let report = e
        .selected_measurements(&bluepencil::MeasurementRequest {
            readability: Some(bluepencil::analysis::readability::ReadabilityMethod::Lens),
            ..Default::default()
        })
        .unwrap()
        .readability
        .unwrap();
    assert_eq!(report.availability, bluepencil::analysis::readability::Availability::UnsupportedLanguage);
    assert!(report.scores.is_none());
    token.cancel();
    assert!(e.grammar(2, &localized, Some(&[]), &token).is_err());
    assert_eq!(e.counters().evidence_extractions, 0);
    assert_eq!(e.pending(), 0);
}

#[cfg(feature = "harper")]
#[test]
fn cached_english_marks_wait_for_speech_and_reject_changed_blocks() {
    use bluepencil::analysis::harper::EnglishChecker;
    let text = "🌷\n\nWe was late for the funeral. I saw the the light.";
    let range = Span::new(text.find("We").unwrap(), text.len());
    let config = AnalysisConfig { extract_evidence: false, diagnostics: Vec::new(), ..Default::default() };
    let mut e = AnalysisEngine::new("marks", text, Format::Plain, config, Lexicons::shared()).unwrap();
    let marks =
        e.writing_marks(&mut EnglishChecker::default(), range, true, true, &CancellationToken::default()).unwrap();
    assert!(marks.pos.iter().all(|mark| mark.span.get(range.slice(text)).is_some()));
    let visible = |engine: &AnalysisEngine, rule: &str| {
        engine.visible_grammar(range, &marks).unwrap().iter().any(|m| m.rule == rule)
    };
    assert!(visible(&e, "Repetition"));
    assert!(!visible(&e, "Agreement"));
    #[cfg(feature = "graph")]
    {
        let graph = bluepencil::narrative_graph::analyze_document(text, &Default::default()).unwrap();
        e.set_graph_document(0, std::sync::Arc::new(graph)).unwrap();
        assert!(visible(&e, "Agreement"));
        e.clear_graph(e.graph_stamp()).unwrap();
        assert!(!visible(&e, "Agreement"));
    }
    e.replace(0, Span::new(range.start, range.start + 2), "He").unwrap();
    assert!(e.visible_grammar(range, &marks).is_err());
    assert_eq!(e.counters().evidence_extractions, 0);
}
