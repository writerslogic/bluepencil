#![cfg(feature = "graph")]
use bluepencil::{
    AnalysisConfig, AnalysisEngine, CancellationToken, Document, Format, Lexicons, Span, analysis, narrative_graph,
};
use std::sync::Arc;

#[test]
fn precomputed_evidence_reuses_extraction_and_preserves_unicode_offsets() {
    let source = "😀 Mara said, \"The café is quiet.\"";
    let evidence = Arc::new(narrative_graph::analyze_document(source, &Default::default()).unwrap());
    let doc = Document::with_graph("test", source, Format::Plain, evidence.clone());
    assert!(Arc::ptr_eq(doc.graph.as_ref().unwrap(), &evidence));
    assert!(analysis::dialogue::ratio(&doc).dialogue_words > 0);
    for span in &doc.dialogue {
        assert!(source.get(span.start..span.end).is_some());
    }
    let at = source.find("Mara").unwrap();
    assert_eq!(doc.position(at).column, 3);
    assert_eq!(source[..at].encode_utf16().count(), 3);
}

#[test]
fn smog_requires_thirty_complete_sentences() {
    assert!(analysis::readability::smog(&Document::parse("short", "A sentence.", Format::Plain)).is_none());
    let text = "Communication improves understanding. ".repeat(30);
    let doc = Document::parse("long", text, Format::Plain);
    assert!(analysis::readability::smog(&doc).unwrap().is_finite());
}

#[test]
fn identical_masked_prose_reuses_evidence_across_source_revisions() {
    let doc = Document::mechanical("source.md", "# One\n\nMara said, “The café is quiet.”", Format::Markdown);
    let evidence = Arc::new(narrative_graph::analyze_document(&doc.prose, &Default::default()).unwrap());
    let mut engine = AnalysisEngine::from_document(doc, AnalysisConfig::default(), Lexicons::shared()).unwrap();
    engine.set_evidence(0, evidence.clone()).unwrap();
    engine.replace(0, Span::new(2, 5), "Two").unwrap();
    assert_eq!(engine.revision(), 1);
    assert!(Arc::ptr_eq(engine.document().graph.as_ref().unwrap(), &evidence));
    assert!(engine.set_evidence(0, evidence).is_err());
    while engine.pending() > 0 {
        engine.advance(16, &CancellationToken::default());
    }
    assert_eq!(engine.counters().evidence_extractions, 0);
}

fn prose_of_len(len: usize) -> String {
    const SENTENCES: [&str; 4] = [
        "Mara walked quickly along the quiet harbor wall. ",
        "The lantern was lit by the old keeper at dusk. ",
        "She said nothing, and the gulls circled slowly overhead. ",
        "Rain fell on the slate roofs of the village. ",
    ];
    let mut text = String::with_capacity(len + 64);
    let mut i = 0;
    while text.len() < len {
        text.push_str(SENTENCES[i % SENTENCES.len()]);
        i += 1;
        if i % 6 == 0 {
            text.push_str("\n\n");
        }
    }
    text.truncate(len);
    text
}

#[test]
fn oversized_text_records_graph_error_and_analysis_still_completes() {
    let limit = narrative_graph::error::TEXT_LIMIT;

    let at_limit = Document::parse("limit", prose_of_len(limit), Format::Plain);
    assert!(at_limit.graph.is_some() && at_limit.graph_error.is_none());

    let source = prose_of_len(limit + 1);
    assert_eq!(source.len(), limit + 1);
    let doc = Document::parse("big", source.clone(), Format::Plain);
    assert!(doc.graph.is_none());
    assert!(doc.graph_error.is_some());

    // A mechanical document has no recorded error, so the queue is built with
    let config = AnalysisConfig { extract_evidence: true, ..AnalysisConfig::default() };
    let mut engine =
        AnalysisEngine::from_document(Document::mechanical("big", source, Format::Plain), config, Lexicons::shared())
            .unwrap();
    let token = CancellationToken::default();
    while engine.pending() > 0 {
        engine.advance(64, &token);
    }
    assert!(engine.document().graph.is_none());
    assert!(engine.document().graph_error.is_some());
    assert_eq!(engine.counters().evidence_extractions, 1);
    let findings = engine.findings(None);
    assert!(findings.iter().any(|f| f.finding.rule == "adverb"), "no mechanical findings");
}

#[test]
fn oversized_text_is_read_in_parts_for_dialogue_and_names() {
    let chapter = "“I saw the lamp, Dorothea,” said Celia.\n\nDorothea walked past Celia to the window.\n\n";
    let chapters = narrative_graph::error::TEXT_LIMIT / chapter.len() + 10;
    let source = chapter.repeat(chapters);
    let doc = Document::parse("long.txt", source.clone(), Format::Plain);
    assert!(doc.graph.is_none() && doc.graph_error.is_some());
    assert_eq!(doc.dialogue.len(), chapters);
    assert!(doc.dialogue.iter().all(|span| span.slice(&source).contains("I saw the lamp")));
    let attributions = analysis::dialogue_tags::attributions(&doc, &Lexicons::shared());
    assert_eq!(attributions.len(), chapters);
    assert!(attributions.iter().all(|a| a.speaker.is_some() && a.speaker == attributions[0].speaker));
}

#[test]
fn a_markup_edit_keeps_dialogue_read_in_parts() {
    let chapter = "“I saw the lamp,” said Celia.\n\n";
    let source = format!("<!-- a -->\n\n{}", chapter.repeat(narrative_graph::error::TEXT_LIMIT / chapter.len() + 1));
    let mut doc = Document::parse("long.md", source, Format::Markdown);
    let before = doc.dialogue.clone();
    assert!(!before.is_empty());
    doc.replace(Span::new(5, 6), "b").unwrap();
    assert_eq!(doc.dialogue, before);
}

/// The CLI skips extraction for these analyses; they must not read names or dialogue evidence.
#[test]
fn evidence_free_analyses_match_without_extraction() {
    let text = "# One\n\nMara walked up the drive. \"I saw the gravel,\" Mara said softly. \
                She felt very tired, perhaps because the door was opened by Ames.\n\n\
                — Are you coming? asked Ames. Mara thought it over. Mara thought it over again.\n\n\
                # Two\n\nThe motel looked old. The old man looked at her. He looked away. \
                \"Really,\" she whispered, \"it is just a piece of cake.\"\n";
    let lex = Lexicons::default();
    for format in [Format::Markdown, Format::Plain] {
        let full = Document::parse("full", text, format);
        let bare = Document::mechanical("full", text, format);
        assert!(full.has_evidence() && !bare.has_evidence());
        let snapshot = |doc: &Document| {
            let finders: [fn(&Document, &Lexicons) -> Vec<bluepencil::analysis::Finding>; 7] = [
                analysis::adverbs::find,
                analysis::cliches::find,
                analysis::filter_words::find,
                analysis::hedges::find,
                analysis::tics::find,
                analysis::nominalization::find,
                analysis::passive::find,
            ];
            format!(
                "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
                doc.word_count(),
                analysis::counts::Counts::of(doc),
                analysis::outline::outline(doc),
                analysis::readability::document(doc),
                analysis::rhythm::rhythm(doc, 3, 2, 40),
                analysis::starters::starters(doc, 2),
                analysis::repetition::repeats(doc, &lex, 2, 5, 2),
                (
                    analysis::profile::profile(doc, analysis::profile::Grain::Sentence, &lex),
                    finders.map(|find| find(doc, &lex)),
                ),
            )
        };
        assert_eq!(snapshot(&full), snapshot(&bare), "{format:?}");
    }
}
