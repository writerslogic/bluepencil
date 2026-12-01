use bluepencil::engine::{Assessment, TrackedFinding};
use bluepencil::{
    AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth, Diagnostic, Document, Format, Lexicons,
    Span,
};
use std::collections::BTreeMap;

fn engine(text: &str, format: Format) -> AnalysisEngine {
    AnalysisEngine::new("test", text, format, AnalysisConfig::default(), Lexicons::default()).unwrap()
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
fn assert_fresh(engine: &mut AnalysisEngine) {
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
