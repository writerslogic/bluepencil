//! Maps BluePencil findings to LSP diagnostics.

use bluepencil::{Document, Finding, Span};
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

/// Maps one `Finding` (adverbs, clichés, hedges, filter words, passive voice, ...)
/// to a diagnostic. These are style suggestions, not errors, so severity is
/// `INFORMATION` and the rule name is carried in `code` for client-side filtering.
pub fn finding_to_diagnostic(doc: &Document, finding: &Finding) -> Diagnostic {
    Diagnostic {
        range: range(doc, finding.span),
        severity: Some(DiagnosticSeverity::INFORMATION),
        code: Some(NumberOrString::String(finding.rule.to_string())),
        code_description: None,
        source: Some(SOURCE.to_string()),
        message: match bluepencil::rules::describe(finding.rule) {
            Some((label, why)) => format!("{label}: {}\n{why}", finding.message),
            None => finding.message.clone(),
        },
        related_information: None,
        tags: None,
        data: None,
    }
}

pub fn tracked_to_diagnostic(doc: &Document, uri: &Url, tracked: &bluepencil::engine::TrackedFinding) -> Diagnostic {
    let mut diagnostic = finding_to_diagnostic(doc, &tracked.finding);
    let mechanical = tracked.replacement.is_some();
    if mechanical {
        diagnostic.severity = Some(DiagnosticSeverity::WARNING);
    }
    if let Some(span) = tracked.related {
        diagnostic.related_information = Some(vec![DiagnosticRelatedInformation {
            location: Location { uri: uri.clone(), range: range(doc, span) },
            message: if mechanical { "Subject".to_owned() } else { format!("previous use: {}", doc.text(span)) },
        }]);
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use bluepencil::Format;

    use super::*;

    #[test]
    fn maps_finding_span_to_zero_indexed_range() {
        let source = "First line.\nSecond line has adverbly words.\n";
        let doc = Document::parse("test", source, Format::Plain);

        let start = source.find("adverbly").unwrap();
        let span = Span::new(start, start + "adverbly".len());
        let finding = Finding { rule: "adverb", message: "adverbly".to_string(), span };

        let diagnostic = finding_to_diagnostic(&doc, &finding);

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
        let finding = Finding { rule: "adverb", message: String::new(), span: Span::new(6, 500) };
        let range = finding_to_diagnostic(&doc, &finding).range;
        assert_eq!(range.start, Position { line: 1, character: 1 });
        assert_eq!(range.end, Position { line: 1, character: 3 });

        let empty = Document::parse("test", "", Format::Plain);
        let range = finding_to_diagnostic(&empty, &finding).range;
        assert_eq!((range.start, range.end), (Position::new(0, 0), Position::new(0, 0)));
    }

    #[test]
    fn counts_astral_characters_as_two_utf16_units() {
        let source = "😀 word\nA 😀 quietly";
        let doc = Document::parse("test", source, Format::Plain);
        let start = source.find("quietly").unwrap();
        let diagnostic = finding_to_diagnostic(
            &doc,
            &Finding { rule: "adverb", message: "quietly".into(), span: Span::new(start, start + 7) },
        );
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
        let finding = engine.findings(None).pop().unwrap();
        let uri = Url::parse("file:///test.txt").unwrap();
        let diagnostic = tracked_to_diagnostic(engine.document(), &uri, &finding);
        assert_eq!(diagnostic.range.start.character, 7);
        assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::WARNING));
        assert!(diagnostic.message.contains("third-person plural subject after the verb"));
        let subject = diagnostic.related_information.unwrap().remove(0);
        assert_eq!(subject.location.range.start.character, 14);
        engine.replace(0, finding.related.unwrap(), "door").unwrap();
        engine.advance(usize::MAX, &token);
        assert!(engine.findings(None).is_empty());
    }
}
