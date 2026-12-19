//! Fused sentence-local diagnostics over the shared token stream.
use std::cell::LazyCell;

use crate::engine::Diagnostic;
use crate::lexicon::{Start, cliche_rule};
use crate::{Document, Finding, Lexicons, Paragraph};

/// Every rule name the cliche lists report under.
pub fn is_cliche(rule: &str) -> bool {
    matches!(rule, "cliche" | "cliche-idiom" | "cliche-fiction" | "cliche-essay" | "redundancy" | "ai-prose")
}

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
        findings.extend(find_paragraph(&doc.prose, p, lex, mask));
    }
    findings
}

pub(crate) fn find_paragraph(prose: &str, p: &Paragraph, lex: &Lexicons, mask: u16) -> Vec<Finding> {
    let mut out = Vec::new();
    for sentence in &p.sentences {
        out.extend(find_words(prose, p, sentence, lex, mask, 0..sentence.words.len(), &mut [0; 6]));
    }
    out
}

pub(crate) fn find_words(
    prose: &str,
    paragraph: &Paragraph,
    sentence: &crate::document::Sentence,
    lex: &Lexicons,
    mask: u16,
    words: std::ops::Range<usize>,
    next: &mut [usize; 6],
) -> Vec<Finding> {
    let mut out = Vec::new();
    let enabled = |d: Diagnostic| mask & (1 << d as u8) != 0;
    let tics = enabled(Diagnostic::Tics) && !lex.tics.is_empty();
    let filter = enabled(Diagnostic::Filter);
    let (hedges, cliches) = (enabled(Diagnostic::Hedges), enabled(Diagnostic::Cliches));
    let tags = LazyCell::new(|| super::pos::Tags::of(prose, sentence));
    for (i, w) in sentence.words[words.clone()].iter().enumerate() {
        let i = i + words.start;
        if enabled(Diagnostic::Adverbs)
            && w.lower.len() > 4
            && w.lower.ends_with("ly")
            && !lex.not_adverbs.contains(&w.lower)
            && !super::adverbs::places_the_claim(&w.lower)
            && !super::hedges::in_name(prose, sentence, i)
            && !tags.not_adverb(w.span)
        {
            out.push(Finding { rule: "adverb", message: w.lower.as_str().to_owned(), span: w.span });
        }
        let start = LazyCell::new(|| Start::new(prose, sentence, i));
        let quoted = (filter || hedges || cliches) && paragraph.quoted_at(w.span.start);
        if filter
            && i >= next[0]
            && lex.filter.reads(quoted)
            && let Some(hit) = lex.filter.match_at(*start)
        {
            next[0] = hit.next;
            if hit.next > i + 1 || !super::filter_words::other_use(prose, sentence, i, lex) {
                out.push(Finding { rule: "filter", message: hit.text, span: hit.span });
            }
        }
        if tics
            && i >= next[1]
            && let Some(hit) = lex.tics.match_at(*start)
        {
            next[1] = hit.next;
            out.push(Finding { rule: "tic", message: hit.text, span: hit.span });
        }
        if hedges
            && i >= next[2]
            && lex.hedges.reads(quoted)
            && let Some((hit, kind)) = lex.hedges.match_at(*start)
        {
            next[2] = hit.next;
            if !super::hedges::other_use(prose, sentence, i, &hit.text, hit.next)
                && !super::hedges::in_name(prose, sentence, i)
            {
                out.push(Finding { rule: kind.rule(), message: hit.text, span: hit.span });
            }
        }
        if cliches
            && i >= next[3]
            && let Some(hit) = lex.cliches.match_at(*start, quoted)
        {
            next[3] = hit.next;
            if !super::cliches::literal_food_phrase(&sentence.words, i, &hit.text) {
                out.push(Finding { rule: cliche_rule(hit.group), message: hit.text, span: hit.span });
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
            && let Some(hit) = lex.nominalizations.match_at(*start)
        {
            next[5] = hit.next;
            let mut message = hit.text;
            if let Some(verb) = lex.nominalizations.suggestion(hit.entry) {
                message.push_str(" -> ");
                message.push_str(verb);
            }
            out.push(Finding { rule: "nominal", message, span: hit.span });
        }
    }
    out
}

/// The sentence-local diagnostic a rule name belongs to.
pub fn diagnostic(rule: &str) -> Option<Diagnostic> {
    Some(match rule {
        "adverb" => Diagnostic::Adverbs,
        "filter" => Diagnostic::Filter,
        rule if super::hedges::is_hedge(rule) => Diagnostic::Hedges,
        rule if is_cliche(rule) => Diagnostic::Cliches,
        "tic" => Diagnostic::Tics,
        "passive" => Diagnostic::Passive,
        "nominal" => Diagnostic::Nominalizations,
        _ => return None,
    })
}

/// Findings per diagnostic, in the order of [`LOCAL_DIAGNOSTICS`].
pub fn counts(findings: &[Finding]) -> [usize; 7] {
    let mut counts = [0; 7];
    for found in findings.iter().filter_map(|finding| diagnostic(finding.rule)) {
        counts[LOCAL_DIAGNOSTICS.iter().position(|d| *d == found).expect("a local diagnostic")] += 1;
    }
    counts
}
