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
