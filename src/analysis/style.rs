//! Fused sentence-local diagnostics over the shared token stream.
use crate::engine::Diagnostic;
use crate::{Document, Finding, Lexicons, Paragraph};

pub const LOCAL_DIAGNOSTICS: [Diagnostic; 7] = [
    Diagnostic::Adverbs,
    Diagnostic::Filter,
    Diagnostic::Hedges,
    Diagnostic::Cliches,
    Diagnostic::Tics,
    Diagnostic::Passive,
    Diagnostic::Nominalizations,
];

pub fn find(doc: &Document, lex: &Lexicons, diagnostics: &[Diagnostic]) -> Vec<Finding> {
    let mask = diagnostics.iter().fold(0, |mask, d| mask | (1 << *d as u8));
    let mut findings = Vec::new();
    for p in &doc.paragraphs {
        findings.extend(find_paragraph(p, lex, mask));
    }
    findings
}

pub(crate) fn find_paragraph(p: &Paragraph, lex: &Lexicons, mask: u16) -> Vec<Finding> {
    let mut out = Vec::new();
    let enabled = |d: Diagnostic| mask & (1 << d as u8) != 0;
    let sets = [
        (Diagnostic::Filter, "filter", &lex.filter),
        (Diagnostic::Hedges, "hedge", &lex.hedges),
        (Diagnostic::Cliches, "cliche", &lex.cliches),
        (Diagnostic::Tics, "tic", &lex.tics),
    ]
    .map(|(d, rule, set)| if enabled(d) && !set.is_empty() { Some((rule, set)) } else { None });
    for sentence in &p.sentences {
        // Each lexicon has independent greedy coverage: a hit in one must not
        // suppress another rule or an overlapping candidate from a different set.
        let mut next = [0usize; 6];
        for (i, w) in sentence.words.iter().enumerate() {
            if enabled(Diagnostic::Adverbs)
                && w.lower.len() > 4
                && w.lower.ends_with("ly")
                && !lex.not_adverbs.contains(&w.lower)
            {
                out.push(Finding { rule: "adverb", message: w.lower.as_str().to_owned(), span: w.span });
            }
            for (index, set) in sets.iter().enumerate() {
                if i < next[index] {
                    continue;
                }
                if let Some((rule, set)) = set
                    && let Some((phrase, span)) = set.match_at(&sentence.words, i)
                {
                    next[index] = i + phrase.len();
                    out.push(Finding { rule, message: phrase.join(" "), span });
                }
            }
            if enabled(Diagnostic::Passive)
                && i >= next[4]
                && let Some((finding, end)) = super::passive::match_at(&sentence.words, i, lex)
            {
                next[4] = end;
                out.push(finding);
            }
            if enabled(Diagnostic::Nominalizations)
                && i >= next[5]
                && let Some((phrase, span)) = lex.nominalizations.match_at(&sentence.words, i)
            {
                next[5] = i + phrase.len();
                let mut message = phrase.join(" ");
                if let Some(verb) = lex.nominalizations.suggestion(&message) {
                    message.push_str(" -> ");
                    message.push_str(verb);
                }
                out.push(Finding { rule: "nominal", message, span });
            }
        }
    }
    out
}

pub fn counts(findings: &[Finding]) -> [usize; 7] {
    let mut counts = [0; 7];
    for finding in findings {
        let index = match finding.rule {
            "adverb" => 0,
            "filter" => 1,
            "hedge" => 2,
            "cliche" => 3,
            "tic" => 4,
            "passive" => 5,
            "nominal" => 6,
            _ => continue,
        };
        counts[index] += 1;
    }
    counts
}
