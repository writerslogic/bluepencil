use bluepencil::engine::{Assessment, RuleStatus, TrackedFinding};
use bluepencil::{
    AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth, Diagnostic, Document, Format, Lexicons,
    MeasurementRequest, Span,
};
use std::collections::{BTreeMap, HashSet};

fn engine(text: &str, format: Format) -> AnalysisEngine {
    AnalysisEngine::new("test", text, format, AnalysisConfig::default(), Lexicons::shared()).unwrap()
}
fn agreement_engine(text: &str, format: Format) -> AnalysisEngine {
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Agreement], ..Default::default() };
    AnalysisEngine::new("test", text, format, config, Lexicons::shared()).unwrap()
}
fn finish(engine: &mut AnalysisEngine) {
    let token = CancellationToken::default();
    while engine.pending() > 0 {
        let delta = engine.advance(16, &token);
        assert!(!delta.resource_limited);
    }
}
type Content = (&'static str, String, Span, Option<Span>, Option<String>);

fn normalized(engine: &AnalysisEngine) -> Vec<Content> {
    engine
        .findings(None)
        .into_iter()
        .map(|f| (f.finding.rule, f.finding.message, f.finding.span, f.related, f.replacement))
        .collect()
}
fn assessments(status: &[RuleStatus]) -> Vec<(Diagnostic, Assessment)> {
    status.iter().map(|s| (s.diagnostic, s.assessment)).collect()
}
fn assert_matches_fresh(engine: &mut AnalysisEngine) -> (AnalysisEngine, Vec<Content>) {
    finish(engine);
    let doc = engine.document();
    let config = engine.config().clone();
    let mut fresh = match doc.editor_breaks() {
        Some(starts) => AnalysisEngine::with_blocks(
            "test",
            doc.source.as_str().to_owned(),
            starts.to_vec(),
            config,
            Lexicons::shared(),
        ),
        None => AnalysisEngine::new("test", doc.source.clone(), doc.format, config, Lexicons::shared()),
    }
    .unwrap();
    finish(&mut fresh);
    assert_eq!(assessments(&engine.status()), assessments(&fresh.status()));
    let findings = normalized(engine);
    assert_eq!(findings, normalized(&fresh));
    (fresh, findings)
}
fn assert_fresh(engine: &mut AnalysisEngine) {
    let (fresh, findings) = assert_matches_fresh(engine);
    let config = engine.config();
    let builtin = Lexicons::shared();
    let localized = builtin.for_language(&config.language);
    let lex = localized.as_ref().unwrap_or(&builtin);
    let status = engine.status();
    let finalized = |d| status.iter().any(|s| s.diagnostic == d && s.assessment == Assessment::Finalized);
    if finalized(Diagnostic::Echoes) {
        use bluepencil::analysis::echoes;
        let unit = if echoes::character_pairs(&config.language) { "characters" } else { "words" };
        let expected: Vec<_> = echoes::configured(engine.document(), lex, config)
            .into_iter()
            .map(|e| (format!("echo: \"{}\" repeated within {} {unit}", e.word, e.distance), e.second, Some(e.first)))
            .collect();
        let actual: Vec<_> = findings
            .iter()
            .filter(|(rule, ..)| *rule == "echo")
            .map(|(_, message, span, related, _)| (message.clone(), *span, *related))
            .collect();
        assert_eq!(actual, expected);
    }
    if finalized(Diagnostic::Repetition) {
        let mut expected: Vec<_> = bluepencil::analysis::repetition::repeats(
            engine.document(),
            lex,
            config.repeat_min,
            config.repeat_max,
            config.repeat_count,
        )
        .into_iter()
        .flat_map(|repeat| {
            repeat
                .spans
                .into_iter()
                .map(move |span| (span, format!("\"{}\" appears {} times", repeat.phrase, repeat.count)))
        })
        .collect();
        expected.sort_unstable();
        let actual: Vec<_> = findings
            .into_iter()
            .filter(|(rule, ..)| *rule == "repeated-phrase")
            .map(|(_, message, span, ..)| (span, message))
            .collect();
        assert_eq!(actual, expected);
    }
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
    let docs = std::slice::from_ref(engine.document());
    let ranked = bluepencil::analysis::frequency::frequency(docs, lex, false, 3);
    for limit in [0, 1, 3, 10] {
        let top = bluepencil::analysis::frequency::top(docs, lex, false, 3, limit);
        assert_eq!(top, ranked[..limit.min(ranked.len())]);
    }
    assert_eq!(
        engine.document().sentences().map(|s| s.span).collect::<Vec<_>>(),
        fresh.document().sentences().map(|s| s.span).collect::<Vec<_>>()
    );
    for (byte, _) in engine.document().source.char_indices().chain([(engine.document().source.len(), ' ')]) {
        assert_eq!(engine.document().position(byte), fresh.document().position(byte));
        let p = engine.document().utf16_position(byte);
        assert_eq!(p, fresh.document().utf16_position(byte));
        assert_eq!(engine.document().byte_offset(p.line, p.column), Some(byte));
    }
}
fn apply(state: &mut BTreeMap<u64, TrackedFinding>, delta: AnalysisDelta, engine: &AnalysisEngine) {
    assert_eq!((delta.revision, delta.pending), (engine.revision(), engine.pending()));
    assert_eq!(assessments(&delta.status), assessments(&engine.status()));
    for id in &delta.removed {
        assert!(state.remove(id).is_some(), "withdrawn ID {id} was not active");
    }
    for finding in state.values_mut() {
        delta.relocate(finding);
    }
    for finding in delta.added {
        assert!(state.insert(finding.id, finding).is_none());
    }
    assert_eq!(state.len(), engine.finding_count());
    let mut seen = HashSet::new();
    engine.visit_findings(None, |f| {
        assert!(seen.insert(f.id), "duplicate ID {}", f.id);
        let p = &state[&f.id];
        assert_eq!((p.owner, p.finding.rule, p.finding.message.as_str()), (f.owner, f.rule, f.message));
        assert_eq!((p.finding.span, p.related, p.replacement.as_deref()), (f.span, f.related, f.replacement));
    });
    assert_eq!(seen.len(), state.len());
}
fn replay_pending(e: &mut AnalysisEngine, state: &mut BTreeMap<u64, TrackedFinding>) {
    let token = CancellationToken::default();
    while e.pending() > 0 {
        let delta = e.advance(1, &token);
        assert!(!delta.resource_limited);
        apply(state, delta, e);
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
    replay_pending(&mut e, &mut state);
    let work = serde_json::to_value(e.counters()).unwrap();
    let source = e.document().source.clone();
    apply(&mut state, e.replace(e.revision(), Span::new(0, source.len()), &source).unwrap(), &e);
    assert_eq!(e.pending(), 0);
    assert_eq!(serde_json::to_value(e.counters()).unwrap(), work);
    let revision = e.revision();
    apply(&mut state, e.replace(revision, Span::new(0, 0), "Élodie waited.\n\n").unwrap(), &e);
    let before = serde_json::to_value(e.snapshot(None)).unwrap();
    let pending = e.pending();
    assert!(e.replace(revision, Span::new(0, 0), "obsolete").is_err());
    assert_eq!(serde_json::to_value(e.snapshot(None)).unwrap(), before);
    assert_eq!(e.document().source, format!("Élodie waited.\n\n{source}"));
    assert_eq!(e.pending(), pending);
    let token = CancellationToken::default();
    token.cancel();
    let cancelled = e.advance(usize::MAX, &token);
    assert!(cancelled.cancelled);
    assert!(cancelled.added.is_empty());
    apply(&mut state, cancelled, &e);
    let at = e.document().source.find("quietly").unwrap();
    apply(&mut state, e.replace(e.revision(), Span::new(at, at + 7), "calmly").unwrap(), &e);
    replay_pending(&mut e, &mut state);
    assert_fresh(&mut e);
    assert!(e.counters().retokenized_words < 2 * e.document().word_count());
}

#[test]
fn selection_depth_budgets_and_unicode_reject_invalid_input() {
    let source = "😀 She moved very slowly.\n\nShe moved very quietly.";
    let mut e = engine(source, Format::Plain);
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs, Diagnostic::Echoes],
        depth: Depth::Immediate,
        max_source_bytes: source.len(),
        ..Default::default()
    };
    e.configure(config.clone()).unwrap();
    assert_eq!(e.pending(), 0);
    assert!(e.status().iter().all(|s| s.assessment == Assessment::Unassessed));
    assert_eq!(e.document().byte_offset(1, 2), None);
    e.configure(AnalysisConfig { depth: Depth::Local, ..config }).unwrap();
    finish(&mut e);
    assert_eq!(e.status()[0].assessment, Assessment::Finalized);
    assert_eq!(e.status()[1].assessment, Assessment::Unassessed);
    let before = serde_json::to_value(e.snapshot(None)).unwrap();
    for span in [Span::new(1, 2), Span { start: 6, end: 5 }, Span::new(0, 0)] {
        assert!(e.replace(e.revision(), span, "x").is_err());
        assert_eq!(e.document().source, source);
        assert_eq!(e.pending(), 0);
        assert_eq!(serde_json::to_value(e.snapshot(None)).unwrap(), before);
    }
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
fn memory_budget_allows_the_last_job_at_the_boundary_and_recovers_after_a_pause() {
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Adverbs], ..Default::default() };
    for extra in [0, 1] {
        let mut e =
            AnalysisEngine::new("budget", "She moved slowly.", Format::Plain, config.clone(), Lexicons::shared())
                .unwrap();
        let bytes = e.retained_bytes();
        e.configure(AnalysisConfig { memory_budget_bytes: bytes - 1, ..config.clone() }).unwrap();
        let token = CancellationToken::default();
        let paused = e.advance(2, &token);
        assert!(paused.resource_limited && paused.added.is_empty());
        assert_eq!((paused.pending, paused.work.local_paragraphs), (1, 0));
        e.configure(AnalysisConfig { memory_budget_bytes: bytes + extra, ..config.clone() }).unwrap();
        assert_eq!(e.retained_bytes(), bytes);
        let done = e.advance(2, &token);
        assert!(!done.resource_limited);
        assert_eq!((done.pending, done.added.len(), done.status[0].assessment), (0, 1, Assessment::Finalized));
    }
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
fn superseding_edits_retain_distant_echo_ids_across_splits_and_joins() {
    let text = "quartzite stone quartzite.\n\n".repeat(160);
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Echoes],
        include_names: true,
        extract_evidence: false,
        echo_window: 9,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", &text, Format::Plain, config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    let last = *state.keys().last().unwrap();
    let before = e.counters().echo_paragraphs;
    for (range, replacement) in
        [(11..12, "x"), (11..12, "t"), (0..0, "Élan quartzite.\n\n"), (0.."Élan quartzite.\n\n".len(), "")]
    {
        let delta = e.replace(e.revision(), Span::new(range.start, range.end), replacement).unwrap();
        assert!(!delta.removed.contains(&last));
        apply(&mut state, delta, &e);
    }
    replay_pending(&mut e, &mut state);
    assert!(state.contains_key(&last));
    assert!(e.counters().echo_paragraphs - before < 10);
    assert_eq!(e.document().source, text);
    assert_fresh(&mut e);
}

#[test]
fn long_tokens_keep_exact_byte_offsets_and_related_spans_when_shifted() {
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Echoes],
        include_names: true,
        extract_evidence: false,
        echo_window: 2,
        ..Default::default()
    };
    for length in 65_534..=65_536 {
        let token = "b".repeat(length);
        let text = format!("A short sentence.\n\nThree other words.\n\n{token} {token}.");
        let mut e = AnalysisEngine::new("test", &text, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
        let mut state = BTreeMap::new();
        replay_pending(&mut e, &mut state);
        assert_eq!(state.len(), 1);
        let id = *state.keys().next().unwrap();
        let delta = e.replace(0, Span::new(1, 1), "é").unwrap();
        apply(&mut state, delta, &e);
        replay_pending(&mut e, &mut state);
        let hit = &state[&id];
        assert_eq!(e.document().text(hit.finding.span), token);
        assert_eq!(e.document().text(hit.related.unwrap()), token);
        assert_eq!(hit.finding.span.end, e.document().source.len() - 1);
        assert_matches_fresh(&mut e);
    }
}

#[test]
fn reused_symbol_and_paragraph_slots_never_inherit_old_lexical_facts() {
    let config = AnalysisConfig {
        diagnostics: vec![
            Diagnostic::Echoes,
            Diagnostic::Usage,
            Diagnostic::Cliches,
            Diagnostic::Adverbs,
            Diagnostic::Filter,
        ],
        include_names: true,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new(
        "test",
        "Quickly she saw two swans and 6 geese. Quartzite quartzites.",
        Format::Plain,
        config,
        Lexicons::shared(),
    )
    .unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    for passage in [
        "It was cold as ice. I could of walked.",
        "They were there. They were there.",
        "Suddenly the lantern fell. Lanterns shone softly.",
        "I see three goats and 7 pigs.",
        "A mirror. Mirrors.",
        "A mirror. Quartzites then quartzite.",
        "The quartzites.",
        "She ran quickly.",
    ] {
        let delta = e.replace(e.revision(), Span::new(0, e.document().source.len()), passage).unwrap();
        apply(&mut state, delta, &e);
        replay_pending(&mut e, &mut state);
        assert_fresh(&mut e);
    }
}

#[test]
fn lexicon_replacement_and_cache_clear_drop_prior_symbol_classifications() {
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Echoes, Diagnostic::Cliches, Diagnostic::Adverbs],
        include_names: true,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new(
        "test",
        "The quartzite gleamed softly.\n\nSmooth quartzite glittered.",
        Format::Plain,
        config,
        Lexicons::shared(),
    )
    .unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    let original = normalized(&e);
    assert_eq!(original.iter().map(|hit| hit.0).collect::<Vec<_>>(), ["adverb", "echo"]);
    let mut custom = (*Lexicons::shared()).clone();
    custom.stopwords.extend(["quartzite"]);
    custom.not_adverbs.extend(["softly"]);
    custom.cliches.extend(["smooth quartzite"]).unwrap();
    apply(&mut state, e.set_lexicons(custom), &e);
    replay_pending(&mut e, &mut state);
    assert_eq!(state.len(), 1);
    assert_eq!(state.values().next().unwrap().finding.rule, "cliche");
    apply(&mut state, e.clear_caches(), &e);
    replay_pending(&mut e, &mut state);
    assert_eq!(state.len(), 1);
    assert_eq!(state.values().next().unwrap().finding.rule, "cliche");
    apply(&mut state, e.set_lexicons(Lexicons::shared()), &e);
    replay_pending(&mut e, &mut state);
    assert_eq!(normalized(&e), original);
}

#[test]
fn a_character_window_reseeds_inside_a_multi_character_token() {
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Echoes],
        language: "zh-Hant".into(),
        include_names: true,
        character_echoes: true,
        echo_window: 2,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", "アカタ\n\nカタ", Format::Plain, config, Lexicons::shared()).unwrap();
    assert_matches_fresh(&mut e);
    assert_eq!(e.finding_count(), 1);
    let end = e.document().source.len();
    for word in ["ナ", "タ"] {
        e.replace(e.revision(), Span::new(end - word.len(), end), word).unwrap();
        assert_matches_fresh(&mut e);
        assert_eq!(e.finding_count(), usize::from(word == "タ"));
    }
}

#[test]
fn nearby_chinese_phrases_are_opt_in_and_keep_their_source_ranges() {
    let source = "風起。白色的船。白色的船來了。";
    let config = AnalysisConfig {
        language: "zh-Hant".into(),
        diagnostics: vec![],
        extract_evidence: false,
        repeat_min: 4,
        repeat_max: 4,
        repeat_count: 2,
        ..Default::default()
    };
    let mut engine = AnalysisEngine::new("scene", source, Format::Plain, config, Lexicons::shared()).unwrap();
    let nearby = |e: &AnalysisEngine, window| {
        e.selected_measurements(&MeasurementRequest { repetition: true, nearby_window: window, ..Default::default() })
            .unwrap()
    };
    assert_eq!(nearby(&engine, Some(4)).repetition_status, Some(Assessment::Unassessed));
    engine.configure(AnalysisConfig { character_echoes: true, ..engine.config().clone() }).unwrap();
    assert_eq!(nearby(&engine, None).repetition_status, Some(Assessment::Unassessed));
    assert!(nearby(&engine, Some(3)).repetition.unwrap().is_empty());
    for window in [4, 5] {
        let result = nearby(&engine, Some(window));
        assert_eq!(result.repetition_status, Some(Assessment::Finalized));
        let phrases = result.repetition.unwrap();
        assert_eq!(phrases.len(), 1);
        let spans = &phrases[0].spans;
        assert_eq!(spans.iter().map(|span| span.slice(source)).collect::<Vec<_>>(), ["白色的船", "白色的船"]);
        assert!(spans[0].end < spans[1].start);
    }
    engine.configure(AnalysisConfig { echo_dialogue: false, ..engine.config().clone() }).unwrap();
    assert_eq!(nearby(&engine, Some(4)).repetition_status, Some(Assessment::Unassessed));
    assert_eq!(engine.counters().evidence_extractions, 0);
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
    let prefix = "😀 She moved slowly. ";
    let source = format!("{prefix}{} lantern quietly.\n\nShe spoke softly.", "the north window closed ".repeat(780));
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs, Diagnostic::Echoes, Diagnostic::Repetition, Diagnostic::Pov],
        include_names: true,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", &source, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    let token = CancellationToken::default();
    let first = e.advance(1, &token);
    assert_eq!(first.work.local_paragraphs, 0);
    assert!(first.pending > 0);
    assert_eq!(first.added[0].finding.span.slice(&source), "slowly");
    let provisional = first.added[0].id;
    apply(&mut state, first, &e);

    let visible = Some(e.document().paragraphs[1].span);
    let moved = e.configure(AnalysisConfig { visible, ..config }).unwrap();
    assert_eq!(moved.status[0].assessment, Assessment::Incomplete);
    apply(&mut state, moved, &e);
    let next = e.advance(1, &token);
    assert_eq!(next.added[0].finding.span.slice(&source), "softly");
    let pending = next.pending;
    let work = serde_json::to_value(&next.work).unwrap();
    apply(&mut state, next, &e);

    let cancelled = CancellationToken::default();
    cancelled.cancel();
    let paused = e.advance(usize::MAX, &cancelled);
    assert!(paused.cancelled && paused.added.is_empty() && paused.removed.is_empty());
    assert_eq!(paused.pending, pending);
    assert_eq!(serde_json::to_value(&paused.work).unwrap(), work);
    apply(&mut state, paused, &e);
    let edit = e.replace(e.revision(), Span::new(0, prefix.len()), "é ").unwrap();
    assert!(edit.removed.contains(&provisional));
    apply(&mut state, edit, &e);
    assert_matches_fresh(&mut e);
}

#[test]
fn one_suffix_shift_preserves_local_and_repeated_findings() {
    let source = format!("He saw bats.\n\n{}", "She opened the black gate slowly.\n\n".repeat(64));
    let at = source.find("ats").unwrap();
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Adverbs, Diagnostic::Repetition],
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", source, Format::Plain, config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    let last = e.document().paragraphs.last().unwrap();
    for rule in ["adverb", "repeated-phrase"] {
        let finding = state.values().find(|f| f.finding.rule == rule && last.span.contains(f.finding.span)).unwrap();
        assert_eq!(finding.owner, last.id);
    }
    let ids = state.keys().copied().collect::<Vec<_>>();
    for (end, replacement, bytes) in [(at, "o", 1), (at + 1, "", -1)] {
        let delta = e.replace(e.revision(), Span::new(at, end), replacement).unwrap();
        let shift = delta.suffix_shift.unwrap();
        assert_eq!((shift.from_byte, shift.shift), (end, bytes));
        assert!(delta.relocated.is_empty() && delta.removed.is_empty());
        apply(&mut state, delta, &e);
        replay_pending(&mut e, &mut state);
        assert_eq!(state.keys().copied().collect::<Vec<_>>(), ids);
        assert_matches_fresh(&mut e);
    }
}

#[test]
fn removing_duplicate_prefixes_at_both_ends_and_in_the_middle_replays_exactly() {
    let paragraph = "Copper gate rattled. Copper latch snapped.";
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Repetition],
        repeat_min: 1,
        repeat_max: 3,
        repeat_count: 2,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e =
        AnalysisEngine::new("test", [paragraph; 5].join("\n\n"), Format::Plain, config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    assert!(!state.is_empty());
    for text in ["Rain fell.", paragraph] {
        for index in [0, 2, 4, 3, 1] {
            let span = e.document().paragraphs[index].span;
            let delta = e.replace(e.revision(), span, text).unwrap();
            apply(&mut state, delta, &e);
            replay_pending(&mut e, &mut state);
            assert_matches_fresh(&mut e);
        }
    }
}

#[test]
fn explicit_owner_move_overrides_the_suffix_shift_for_both_agreement_spans() {
    let text = "The locks is rusty.\n\nThe keys is missing.";
    let mut e = agreement_engine(text, Format::Plain);
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    let before = e.findings(None);
    assert_eq!(before.len(), 2);
    let (locks, keys) = (before[0].id, before[1].id);
    let inserted = "The keys is missing.\n\n";
    let delta = e.replace(0, Span::new(0, 0), inserted).unwrap();
    assert_eq!(delta.suffix_shift.unwrap().shift, inserted.len() as isize);
    let moved = delta.relocated.iter().find(|r| r.owner == before[1].owner).unwrap();
    assert_eq!((moved.from, moved.to), (text.find("The keys").unwrap(), 0));
    apply(&mut state, delta, &e);
    for (id, subject) in [(keys, "keys"), (locks, "locks")] {
        let f = &state[&id];
        assert_eq!(e.document().text(f.related.unwrap()), subject);
        assert_eq!(e.document().text(f.finding.span), "is");
        assert_eq!(f.replacement.as_deref(), Some("are"));
    }
    assert_eq!(state[&keys].related.unwrap().start, "The ".len());
    assert_eq!(state[&locks].related.unwrap().start, inserted.len() + "The ".len());
    replay_pending(&mut e, &mut state);
    assert_matches_fresh(&mut e);
}

#[test]
fn run_endpoints_shift_across_an_edit_but_a_title_breaks_both_runs() {
    let source = "She cooked. She waited. She ate.";
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Rhythm, Diagnostic::Starters],
        rhythm_run: 3,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", source, Format::Plain, config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    assert_eq!(state.len(), 2);
    let passes = e.counters().contextual_passes;
    let word = Span::new("She ".len(), "She cooked".len());
    let delta = e.replace(e.revision(), word, "sautéed").unwrap();
    let shift = delta.suffix_shift.unwrap();
    assert_eq!((shift.from_byte, shift.shift), (word.end, 2));
    assert!(delta.removed.is_empty());
    apply(&mut state, delta, &e);
    replay_pending(&mut e, &mut state);
    assert_matches_fresh(&mut e);
    assert_eq!(e.counters().contextual_passes, passes);
    assert!(state.values().all(|f| f.finding.span == Span::new(0, e.document().source.len())));

    let at = e.document().source.find("waited").unwrap();
    apply(&mut state, e.replace(e.revision(), Span::new(at, at + 1), "W").unwrap(), &e);
    replay_pending(&mut e, &mut state);
    assert_matches_fresh(&mut e);
    assert!(state.is_empty());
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
fn lowering_depth_during_indexing_leaves_repetition_measurements_available() {
    let text = "Copper gate.\n\nCopper gate.";
    let full = AnalysisConfig {
        diagnostics: vec![Diagnostic::Repetition],
        repeat_min: 2,
        repeat_max: 2,
        repeat_count: 2,
        ..Default::default()
    };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, full.clone(), Lexicons::shared()).unwrap();
    let request = MeasurementRequest { repetition: true, ..Default::default() };
    let first = e.advance(1, &CancellationToken::default());
    assert_eq!(first.work.ngram_paragraphs, 1);
    let partial = e.selected_measurements(&request).unwrap();
    assert_eq!(partial.repetition_status, Some(Assessment::Incomplete));
    assert!(partial.repetition.is_none());
    e.configure(AnalysisConfig { depth: Depth::Local, ..full.clone() }).unwrap();
    finish(&mut e);
    assert_eq!(e.status()[0].assessment, Assessment::Unassessed);
    let report = e.selected_measurements(&request).unwrap();
    assert_eq!(report.repetition_status, Some(Assessment::Finalized));
    let repeats = report.repetition.unwrap();
    assert_eq!((repeats[0].phrase.as_str(), repeats[0].spans.len()), ("copper gate", 2));
    e.configure(full).unwrap();
    assert_matches_fresh(&mut e);
    assert_eq!(e.finding_count(), 2);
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
    let mut analyzer = agreement_engine(text, Format::Plain);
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
    let (first, second) = (doc.dialogue[0], doc.dialogue[1]);
    for (old, new, shift) in [("keys", "clés", 1), ("clés", "keys", 0)] {
        let work = doc.replace(Span::new(start, start + old.len()), new).unwrap();
        let fresh = Document::mechanical("scene", &doc.source, Format::Fountain);
        assert_eq!(doc.dialogue[0], Span::new(first.start, first.end + shift));
        assert_eq!(doc.dialogue[1], Span::new(second.start + shift, second.end + shift));
        assert_eq!(doc.dialogue, fresh.dialogue);
        assert_eq!(doc.prose, fresh.prose);
        assert_eq!(doc.word_count(), fresh.word_count());
        assert!(work.rescanned_bytes < text.len());
    }
    assert_eq!(doc.source, text);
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
        let edit = retained.replace(revision, Span::new(at, at + needle.len()), replacement).unwrap();
        apply(&mut state, edit, &retained);
        assert!(retained.explain_agreement(revision, 0).is_err());
        assert!(retained.apply_agreement(revision, initial[0].id).is_err());
        let canceled = CancellationToken::default();
        canceled.cancel();
        let delta = retained.advance(usize::MAX, &canceled);
        assert!(delta.cancelled && delta.added.is_empty());
        apply(&mut state, delta, &retained);
        replay_pending(&mut retained, &mut state);
        assert_fresh(&mut retained);
        let bytes = &retained.document().source;
        for f in state.values() {
            assert!(f.finding.span.get(bytes).is_some());
            assert!(f.related.is_some_and(|s| s.get(bytes).is_some()));
        }
    }
    let only = retained.findings(None);
    assert_eq!(only.len(), 1);
    let revision = retained.revision();
    assert!(retained.apply_agreement(revision, initial[0].id).is_err());
    let delta = retained.apply_agreement(revision, only[0].id).unwrap();
    assert!(delta.removed.contains(&only[0].id));
    apply(&mut state, delta, &retained);
    assert!(retained.document().source.ends_with("I know she was here."));
    replay_pending(&mut retained, &mut state);
    assert!(state.is_empty());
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
    assert_matches_fresh(&mut engine);
    assert_eq!(engine.findings(None)[0].id, findings[0].id);
}

#[test]
fn usage_shares_pending_modal_messages_and_releases_the_last_copy() {
    let gap = " ".repeat(4096);
    let text = format!("I could{gap}of gone.\n\n").repeat(16);
    let off = AnalysisConfig { diagnostics: vec![], extract_evidence: false, ..Default::default() };
    let on = AnalysisConfig { diagnostics: vec![Diagnostic::Usage], ..off.clone() };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, off.clone(), Lexicons::shared()).unwrap();
    finish(&mut e);
    let base = e.retained_bytes();
    e.configure(on.clone()).unwrap();
    finish(&mut e);
    let cost = e.retained_bytes() - base;
    assert!(cost >= gap.len() && cost < e.document().source.len() / 2, "{cost}");
    e.configure(off).unwrap();
    finish(&mut e);
    assert!(e.retained_bytes() < base + gap.len());
    e.configure(on).unwrap();
    let at = e.document().source.find("could").unwrap();
    finish(&mut e);
    e.replace(e.revision(), Span::new(at, at + 5), "would").unwrap();
    assert_matches_fresh(&mut e);
}

#[test]
fn changing_an_owner_during_a_partial_usage_scan_preserves_surviving_ids() {
    let text = "We had three cats and four dogs. We saw 6 birds.\n\n".repeat(530);
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Usage], extract_evidence: false, ..Default::default() };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    let token = CancellationToken::default();
    let delta = e.advance(e.document().paragraphs.len() + 1, &token);
    assert!(delta.pending > 0 && !delta.added.is_empty());
    apply(&mut state, delta, &e);
    let survivor = *state.keys().last().unwrap();
    let at = e.document().source.find("6 birds").unwrap();
    let delta = e.replace(e.revision(), Span::new(at, at + 1), "seven").unwrap();
    apply(&mut state, delta, &e);
    replay_pending(&mut e, &mut state);
    assert!(state.contains_key(&survivor));
    assert_eq!(state.len(), 529);
    assert_matches_fresh(&mut e);
}

#[test]
fn usage_rechecks_counts_after_an_edit_elsewhere() {
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::Usage], ..Default::default() };
    let mut doc =
        AnalysisEngine::new("t", "Two dogs.\n\nIts for me. I saw 3 cats.", Format::Plain, config, Lexicons::shared())
            .unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut doc, &mut state);
    assert_eq!(state.len(), 1);
    let original = state.values().next().unwrap();
    assert_eq!(original.finding.rule, "homonym");
    let (homonym, owner, start) = (original.id, original.owner, original.finding.span.start);
    let before = doc.counters().usage_paragraphs;
    let prefix = "Four birds. ";
    let delta = doc.replace(doc.revision(), Span::new(0, 0), prefix).unwrap();
    assert!(!delta.removed.contains(&homonym));
    apply(&mut state, delta, &doc);
    assert_eq!(state[&homonym].finding.span.start, start + prefix.len());
    replay_pending(&mut doc, &mut state);
    assert_matches_fresh(&mut doc);
    let findings = doc.findings(None);
    assert_eq!(findings.iter().map(|f| f.finding.rule).collect::<Vec<_>>(), ["homonym", "numeral"]);
    assert_eq!(findings[0].id, homonym);
    let numeral = findings[1].id;
    assert_eq!(doc.document().text(state[&numeral].finding.span), "3");
    assert_eq!(state[&homonym].owner, owner);
    assert_eq!(doc.counters().usage_paragraphs, before + 1);

    apply(&mut state, doc.replace(doc.revision(), Span::new(0, 0), "5 frogs.\n\n").unwrap(), &doc);
    replay_pending(&mut doc, &mut state);
    assert_matches_fresh(&mut doc);
    assert!(!state.contains_key(&numeral));
    assert_eq!(state.len(), 1);
    assert_eq!(state[&homonym].finding.rule, "homonym");
    assert_eq!(doc.counters().usage_paragraphs, before + 2);
}

#[test]
fn a_diagnostic_reports_only_the_rules_it_names() {
    let quoted = "“Stop,” she exclaimed. “No,” he shrugged. “Wait,” she said softly.\n\n";
    let run = "She really walked very slowly to the door. She felt the door was locked by the guard. \
               She had to make a decision at the end of the day. The men was late.\n\n";
    let source = format!("{quoted}{}", run.repeat(4));
    let mut seen = HashSet::new();
    for diagnostic in Diagnostic::ALL {
        let config = AnalysisConfig { diagnostics: vec![diagnostic], long_sentence: 5, ..Default::default() };
        let mut engine = AnalysisEngine::new("t", source.as_str(), Format::Plain, config, Lexicons::shared()).unwrap();
        finish(&mut engine);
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
        let config = AnalysisConfig {
            language: language.into(),
            repeat_min: 1,
            repeat_max: 1,
            repeat_count: 2,
            ..Default::default()
        };
        let assert_filtered = |e: &AnalysisEngine| {
            let found = echo_and_repeat_words(e);
            assert!(found.iter().any(|m| m.starts_with("echo")), "{language}: {found:?}");
            assert!(found.iter().any(|m| m.starts_with('"')), "{language}: {found:?}");
            assert!(found.iter().all(|m| m.contains(content)), "{language}: {found:?}");
        };
        let mut e = AnalysisEngine::new("test", text, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
        finish(&mut e);
        assert_filtered(&e);
        let english = AnalysisConfig { language: "en".into(), ..config.clone() };
        e.configure(english).unwrap();
        assert_matches_fresh(&mut e);
        assert!(echo_and_repeat_words(&e).iter().any(|m| m.contains(content)), "{language} read as English");
        e.configure(config).unwrap();
        assert_matches_fresh(&mut e);
        assert_filtered(&e);
    }
}

#[cfg(feature = "graph")]
#[test]
fn german_nouns_echo_once_the_german_reader_keeps_them_out_of_the_names() {
    let text = "Anna öffnete die Tür und trat in das Haus. Das Haus war still, und Anna wartete.";
    let echoes = |e: &AnalysisEngine, word: &str| echo_and_repeat_words(e).iter().any(|m| m.contains(word));
    let config = AnalysisConfig { language: "de".into(), ..Default::default() };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, config.clone(), Lexicons::shared()).unwrap();
    finish(&mut e);
    assert!(echoes(&e, "haus") && !echoes(&e, "anna"), "{:?}", echo_and_repeat_words(&e));
    e.configure(AnalysisConfig { language: "en".into(), ..config.clone() }).unwrap();
    assert_matches_fresh(&mut e);
    assert!(!echoes(&e, "haus"), "the English reader takes a capitalized noun for a name");
    e.configure(config).unwrap();
    assert_matches_fresh(&mut e);
    assert!(echoes(&e, "haus"), "{:?}", echo_and_repeat_words(&e));
}

#[test]
fn an_elided_article_does_not_hide_an_echo() {
    for (language, text, content) in [
        ("fr", "Un homme entra dans la salle. Elle regarda l\u{2019}homme.", "homm"),
        ("it", "Un anno passò in fretta. Alla fine dell'anno partì.", "anno"),
    ] {
        let config = AnalysisConfig { language: language.into(), ..Default::default() };
        let mut e = AnalysisEngine::new("test", text, Format::Plain, config, Lexicons::shared()).unwrap();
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
    use bluepencil::analysis::readability::ReadabilityMethod;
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
    let mut e = AnalysisEngine::new("selection", &original, Format::Plain, config, Lexicons::shared()).unwrap();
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
        let (fresh, _) = assert_matches_fresh(&mut e);
        let compare = |request: &MeasurementRequest| {
            let current = e.selected_measurements(request).unwrap();
            let mut expected = fresh.selected_measurements(request).unwrap();
            expected.revision = current.revision;
            expected.sequence = current.sequence;
            #[cfg(feature = "graph")]
            {
                expected.graph_stamp = current.graph_stamp;
            }
            assert_eq!(serde_json::to_value(&current).unwrap(), serde_json::to_value(expected).unwrap());
            assert_eq!(current.repetition_status, Some(Assessment::Finalized));
            assert!(!current.repetition.as_ref().unwrap().is_empty());
            assert!(!current.lens_echoes.as_ref().unwrap().is_empty());
            assert!(!current.rhythm.as_ref().unwrap().findings.is_empty());
            current
        };
        for method in [ReadabilityMethod::BluePencil, ReadabilityMethod::Lens] {
            request.readability = Some(method);
            request.range = None;
            compare(&request);
            request.range = Some(Span::new(start.len(), source.len()));
            let excerpt = compare(&request);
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
fn editor_starters_and_readability_share_lexical_sentence_boundaries() {
    let text = "She crossed the narrow bridge. she found the empty watchtower. she called.";
    assert_eq!(Document::mechanical("plain", text, Format::Plain).sentences().count(), 1);
    let separate = Document::mechanical("plain", text.replace(". she", ".\nShe"), Format::Plain);
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Rhythm, Diagnostic::Starters],
        long_sentence: 10,
        extract_evidence: false,
        ..Default::default()
    };
    let mut e = AnalysisEngine::with_blocks("editor", text.into(), vec![], config, Lexicons::shared()).unwrap();
    let request = MeasurementRequest { editor: true, sentences: true, ..Default::default() };
    finish(&mut e);
    assert_eq!(e.selected_measurements(&request).unwrap().editor.unwrap().sentences, 3);
    assert_eq!(e.document().readability_totals(), separate.readability_totals());
    assert!(matches!(normalized(&e).as_slice(), [("repeated-starter", _, span, ..)] if span.slice(text) == text));

    e.replace(e.revision(), Span::new(0, "She crossed ".len()), "42. She crossed\n").unwrap();
    assert_fresh(&mut e);
    let source = &e.document().source;
    let result = e.selected_measurements(&request).unwrap();
    let editor = result.editor.unwrap();
    assert_eq!((editor.paragraphs, editor.sentences, result.counts.sentences), (1, 4, 3));
    assert_eq!(e.document().readability_totals(), separate.readability_totals());
    assert_eq!(
        result.sentences.unwrap().iter().map(|span| span.slice(source)).collect::<Vec<_>>(),
        ["She crossed\nthe narrow bridge.", "she found the empty watchtower.", "she called."]
    );
    assert!(matches!(
        normalized(&e).as_slice(),
        [("repeated-starter", _, span, ..)] if *span == Span::new("42. ".len(), source.len())
    ));
}

#[test]
fn editor_named_reporting_clause_does_not_start_a_run_until_the_verb_changes() {
    let text = "“Go!” Élodie said. Élodie turned. Élodie ran.";
    let config =
        AnalysisConfig { diagnostics: vec![Diagnostic::Starters], extract_evidence: false, ..Default::default() };
    let mut e = AnalysisEngine::with_blocks("editor", text.into(), vec![], config, Lexicons::shared()).unwrap();
    finish(&mut e);
    assert_eq!(e.document().readability_totals().sentences, 3);
    assert_eq!(e.document().sentences().next().unwrap().span.slice(text), "“Go!” Élodie said.");
    assert!(normalized(&e).is_empty());

    let verb = text.find("said").unwrap();
    e.replace(e.revision(), Span::new(verb, verb + 4), "rose").unwrap();
    let (_, findings) = assert_matches_fresh(&mut e);
    assert_eq!(e.document().readability_totals().sentences, 4);
    assert!(matches!(
        findings.as_slice(),
        [("repeated-starter", _, span, ..)] if span.slice(&e.document().source) == "Élodie rose. Élodie turned. Élodie ran."
    ));
}

#[test]
fn explicit_blocks_preserve_hard_breaks_and_rebase_after_edits() {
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
fn reclassifying_a_hard_break_withdraws_and_restores_a_crossing_repeat() {
    let text = "copper\ngate. copper gate.";
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Repetition],
        repeat_min: 2,
        repeat_max: 2,
        repeat_count: 2,
        ..Default::default()
    };
    let mut e = AnalysisEngine::with_blocks("blocks", text.into(), vec![], config, Lexicons::shared()).unwrap();
    let mut state = BTreeMap::new();
    replay_pending(&mut e, &mut state);
    assert_eq!(state.len(), 2);
    let at = text.find('\n').unwrap();
    let lf = Span::new(at, at + 1);
    assert_eq!(e.findings(Some(lf))[0].finding.span.slice(text), "copper\ngate");
    for (starts, count) in [(&[1][..], 0), (&[][..], 2)] {
        let revision = e.revision();
        let delta = e.replace_blocks(revision, lf, "\n", starts).unwrap();
        assert_eq!(delta.revision, revision + 1);
        assert_eq!(e.document().source, text);
        apply(&mut state, delta, &e);
        replay_pending(&mut e, &mut state);
        assert_eq!(state.len(), count);
        assert_matches_fresh(&mut e);
    }
}

#[test]
fn repeated_editor_splits_and_joins_match_fresh_blocks_and_cached_totals() {
    use bluepencil::analysis::readability::ReadabilityMethod;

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
            let expected = direct.selected_measurements(&request).unwrap();
            let actual = engine.selected_measurements(&MeasurementRequest { words: true, ..request }).unwrap();
            if method == ReadabilityMethod::Lens {
                let spans = bluepencil::text::tokenize::alphabetic_words(&direct.document().prose);
                assert!(spans.eq(actual.words.unwrap()));
            }
            assert_eq!(actual.paragraphs, expected.paragraphs);
            assert_eq!(actual.sentences, expected.sentences);
            assert_eq!(actual.editor, expected.editor);
            assert_eq!(actual.readability, expected.readability);
        }
    }
}

#[test]
fn grammar_requests_bound_project_terms_before_checking_the_scene() {
    use bluepencil::analysis::grammar::GrammarRequest;
    use serde_json::{from_value, json};
    let request = |dictionary: Vec<String>| {
        from_value::<GrammarRequest>(json!({"limit":1,"selection":{"dictionary":dictionary}}))
    };
    for len in [127, 128, 129] {
        assert_eq!(request(vec!["a".repeat(len - 2) + "é"]).is_ok(), len <= 128);
    }
    for count in [4095, 4096, 4097] {
        assert_eq!(request(vec!["Term".into(); count]).is_ok(), count <= 4096);
    }
    let text = "She recieved the the box.";
    let e = engine(text, Format::Plain);
    let token = CancellationToken::default();
    let mut check = request(vec!["Recieved".into()]).unwrap();
    let result = e.selected_grammar(&check, &token).unwrap();
    assert!(!result.limited);
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].span.slice(text), "the");
    for (limit, allowed) in [(0, false), (1, true), (2, true), (65_535, true), (65_536, true), (65_537, false)] {
        check.limit = limit;
        assert_eq!(e.selected_grammar(&check, &token).is_ok(), allowed);
    }
    check.limit = 1;
    token.cancel();
    assert_eq!(e.selected_grammar(&check, &token).unwrap_err(), "grammar check cancelled");
    assert_eq!(e.counters().evidence_extractions, 0);
}

#[test]
fn local_spelling_needs_no_reader_and_respects_dictionary_language_and_cancellation() {
    use bluepencil::analysis::grammar::{FindingKind, Selection};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let text = "😀 They recieved it. She held the the letter.";
    let config = AnalysisConfig { diagnostics: Vec::new(), ..Default::default() };
    let mut e = AnalysisEngine::new("words", text, Format::Plain, config, Lexicons::shared()).unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let token = CancellationToken::from_flag(flag.clone());
    let selection = Selection::default();
    let (typos, clipped) = e.grammar(1, &selection, None, &token).unwrap();
    assert!(clipped);
    assert_eq!(typos[0].span.slice(text), "recieved");
    assert_eq!(typos[0].replacements[0], "received");
    assert_eq!(e.document().alphabetic_words().len(), 8);
    assert_eq!(e.grammar(1, &selection, None, &token).unwrap(), (typos, clipped));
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
        .selected_measurements(&MeasurementRequest {
            readability: Some(bluepencil::analysis::readability::ReadabilityMethod::Lens),
            ..Default::default()
        })
        .unwrap()
        .readability
        .unwrap();
    assert_eq!(report.availability, bluepencil::analysis::readability::Availability::UnsupportedLanguage);
    assert!(report.scores.is_none());
    flag.store(true, Ordering::Release);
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
    assert!(!marks.pos.is_empty());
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
