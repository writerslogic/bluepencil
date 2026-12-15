//! Maps BluePencil findings to LSP diagnostics.

use bluepencil::engine::FindingRef;
use bluepencil::{Document, Span};
use tower_lsp::lsp_types::{
    Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, Location, NumberOrString, Position, Range, Url,
};

const SOURCE: &str = "bluepencil";

/// Converts a byte-offset `Span` into an LSP `Range`, clamping offsets past the end.
pub fn range(doc: &Document, span: Span) -> Range {
    fn position(doc: &Document, offset: usize) -> Position {
        let offset = offset.min(doc.source.len());
        let p = doc.utf16_position(offset);
        let line = (p.line - 1) as u32;
        let character = (p.column - 1) as u32;
        Position { line, character }
    }
    Range { start: position(doc, span.start), end: position(doc, span.end) }
}

/// Style suggestions are `INFORMATION`; a finding with a mechanical correction is a `WARNING`.
/// The rule name is carried in `code` for client-side filtering.
pub fn diagnostic(doc: &Document, uri: &Url, finding: &FindingRef<'_>) -> Diagnostic {
    let correctable = finding.replacement.is_some();
    let related_information = finding.related.map(|span| {
        let message = if correctable { "Subject".to_owned() } else { format!("previous use: {}", doc.text(span)) };
        vec![DiagnosticRelatedInformation { location: Location { uri: uri.clone(), range: range(doc, span) }, message }]
    });
    Diagnostic {
        range: range(doc, finding.span),
        severity: Some(if correctable { DiagnosticSeverity::WARNING } else { DiagnosticSeverity::INFORMATION }),
        code: Some(NumberOrString::String(finding.rule.to_owned())),
        source: Some(SOURCE.to_owned()),
        message: match bluepencil::rules::describe(finding.rule) {
            Some((label, why)) => format!("{label}: {}\n{why}", finding.message),
            None => finding.message.to_owned(),
        },
        related_information,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use bluepencil::Format;

    use super::*;

    fn adverb(doc: &Document, message: &str, span: Span) -> Diagnostic {
        let finding = FindingRef { id: 1, owner: 0, rule: "adverb", message, span, related: None, replacement: None };
        diagnostic(doc, &Url::parse("file:///test.txt").unwrap(), &finding)
    }

    #[test]
    fn maps_finding_span_to_zero_indexed_range() {
        let source = "First line.\nSecond line has adverbly words.\n";
        let doc = Document::parse("test", source, Format::Plain);

        let start = source.find("adverbly").unwrap();
        let diagnostic = adverb(&doc, "adverbly", Span::new(start, start + "adverbly".len()));

        assert_eq!(diagnostic.range.start, Position { line: 1, character: 16 });
        assert_eq!(diagnostic.range.end, Position { line: 1, character: 24 });
        assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::INFORMATION));
        assert_eq!(diagnostic.source, Some(SOURCE.to_string()));
        assert_eq!(diagnostic.code, Some(NumberOrString::String("adverb".to_string())));
        assert!(diagnostic.message.starts_with("Adverb: adverbly\n"));
    }

    #[test]
    fn spans_past_the_end_clamp_to_the_document_end() {
        let doc = Document::parse("test", "One.\nTwo", Format::Plain);
        let range = adverb(&doc, "", Span::new(6, 500)).range;
        assert_eq!(range.start, Position { line: 1, character: 1 });
        assert_eq!(range.end, Position { line: 1, character: 3 });

        let empty = Document::parse("test", "", Format::Plain);
        let range = adverb(&empty, "", Span::new(6, 500)).range;
        assert_eq!((range.start, range.end), (Position::new(0, 0), Position::new(0, 0)));
    }

    #[test]
    fn counts_astral_characters_as_two_utf16_units() {
        let source = "😀 word\nA 😀 quietly";
        let doc = Document::parse("test", source, Format::Plain);
        let start = source.find("quietly").unwrap();
        let diagnostic = adverb(&doc, "quietly", Span::new(start, start + 7));
        assert_eq!(diagnostic.range.start, Position { line: 1, character: 5 });
        assert_eq!(diagnostic.range.end, Position { line: 1, character: 12 });
    }

    #[test]
    fn agreement_diagnostic_keeps_its_governing_subject_after_a_utf16_edit() {
        use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Lexicons};

        let mut engine = AnalysisEngine::new(
            "test",
            "😀 Why is the doors locked?",
            Format::Plain,
            AnalysisConfig { diagnostics: vec![bluepencil::Diagnostic::Agreement], ..Default::default() },
            Lexicons::shared(),
        )
        .unwrap();
        let token = CancellationToken::default();
        engine.advance(usize::MAX, &token);
        let uri = Url::parse("file:///test.txt").unwrap();
        let finding = bluepencil::review::findings(&engine, &Default::default(), 0, None).remove(0);
        let related = finding.related;
        let diagnostic = diagnostic(engine.document(), &uri, &finding);
        assert_eq!(diagnostic.range.start.character, 7);
        assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::WARNING));
        assert!(diagnostic.message.contains("third-person plural subject after the verb"));
        let subject = diagnostic.related_information.unwrap().remove(0);
        assert_eq!(subject.location.range.start.character, 14);
        engine.replace(0, related.unwrap(), "door").unwrap();
        engine.advance(usize::MAX, &token);
        assert!(engine.findings(None).is_empty());
    }
}
