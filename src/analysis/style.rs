//! Sentence-local diagnostics and optional style observations over the shared token stream.
use std::cell::LazyCell;

use foldhash::{HashSet, HashSetExt};

use crate::engine::Diagnostic;
use crate::lexicon::{Start, cliche_rule};
use crate::{Document, Finding, Lexicons, Paragraph, Sentence, Span, Word};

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

const OPTIONAL: [Diagnostic; 5] = [
    Diagnostic::Transitions,
    Diagnostic::PronounOpenings,
    Diagnostic::Alliteration,
    Diagnostic::VagueWords,
    Diagnostic::StickySentences,
];

/// Selected style observations. Openings and vague words use the document's speech coverage.
pub fn find(doc: &Document, lex: &Lexicons, diagnostics: &[Diagnostic]) -> Vec<Finding> {
    let mask = diagnostics.iter().fold(0u32, |mask, d| mask | (1 << *d as u8));
    let mut findings = Vec::new();
    if LOCAL_DIAGNOSTICS.iter().any(|d| mask & (1 << *d as u8) != 0) {
        for p in &doc.paragraphs {
            findings.extend(find_paragraph(&doc.prose, p, lex, mask));
        }
    }
    for diagnostic in OPTIONAL.into_iter().filter(|d| diagnostics.contains(d)) {
        let mut stream = StyleStream::new(diagnostic);
        for sentence in doc.sentences() {
            stream.observe(doc, sentence, lex, &mut findings);
        }
    }
    findings
}

pub(crate) fn find_paragraph(prose: &str, p: &Paragraph, lex: &Lexicons, mask: u32) -> Vec<Finding> {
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
    mask: u32,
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

const TRANSITIONS: &[&str] = &[
    "accordingly",
    "afterward",
    "afterwards",
    "also",
    "besides",
    "consequently",
    "eventually",
    "finally",
    "furthermore",
    "however",
    "indeed",
    "instead",
    "meanwhile",
    "moreover",
    "nevertheless",
    "next",
    "otherwise",
    "soon",
    "suddenly",
    "then",
    "therefore",
    "thus",
];
const VAGUE: &[&str] = &["somehow", "somewhat", "stuff", "thing", "things", "various"];
const PRONOUN_RUN: usize = 4;

pub(crate) enum StyleStream {
    Transitions { end: usize, previous: bool },
    Pronouns { end: usize, count: usize, seen: u8 },
    Alliteration,
    Vague,
    Sticky,
}

impl StyleStream {
    pub(crate) fn new(diagnostic: Diagnostic) -> Self {
        match diagnostic {
            Diagnostic::Transitions => Self::Transitions { end: 0, previous: false },
            Diagnostic::PronounOpenings => Self::Pronouns { end: 0, count: 0, seen: 0 },
            Diagnostic::Alliteration => Self::Alliteration,
            Diagnostic::VagueWords => Self::Vague,
            Diagnostic::StickySentences => Self::Sticky,
            _ => unreachable!("not an optional style observation"),
        }
    }

    pub(crate) fn observe(&mut self, doc: &Document, sentence: &Sentence, lex: &Lexicons, out: &mut Vec<Finding>) {
        match self {
            Self::Transitions { end, previous } => {
                let (broken, first) = opening(doc, sentence, end);
                let transition = first.filter(|word| TRANSITIONS.contains(&word.lower.as_str()));
                if let Some(word) = transition
                    && *previous
                    && !broken
                {
                    out.push(Finding {
                        rule: "transition",
                        message: format!(
                            "\"{}\" opens a second sentence in a row with a transition",
                            doc.text(word.span)
                        ),
                        span: word.span,
                    });
                }
                *previous = transition.is_some();
            }
            Self::Pronouns { end, count, seen } => {
                let (broken, first) = opening(doc, sentence, end);
                let pronoun = first.and_then(|word| {
                    let index = super::mixups::PRONOUNS.iter().position(|&p| p == word.lower.as_str())?;
                    Some((index, word.span))
                });
                if broken || pronoun.is_none() {
                    *count = 0;
                    *seen = 0;
                }
                if let Some((index, span)) = pronoun {
                    *count += 1;
                    *seen |= 1 << index;
                    if *count == PRONOUN_RUN && seen.count_ones() > 1 {
                        out.push(Finding {
                            rule: "pronoun-opening",
                            message: format!("{PRONOUN_RUN} sentences in a row open with a pronoun"),
                            span,
                        });
                    }
                }
            }
            Self::Alliteration => alliteration(doc, sentence, lex, out),
            Self::Vague => {
                for word in &sentence.words {
                    if VAGUE.contains(&word.lower.as_str()) && !doc.overlaps_dialogue(word.span) {
                        out.push(Finding {
                            rule: "vague",
                            message: format!("\"{}\" names nothing in particular", doc.text(word.span)),
                            span: word.span,
                        });
                    }
                }
            }
            Self::Sticky => sticky(sentence, lex, out),
        }
    }
}

fn opening<'a>(doc: &Document, sentence: &'a Sentence, end: &mut usize) -> (bool, Option<&'a Word>) {
    let broken = doc.text(Span::new(*end, sentence.span.start)).contains('\n');
    *end = sentence.span.end;
    (broken, sentence.words.first().filter(|word| !doc.overlaps_dialogue(word.span)))
}

fn opening_sound(word: &str) -> Option<&str> {
    let mut chars = word.chars();
    let first = chars.next()?;
    Some(match (first, chars.next().unwrap_or(' ')) {
        ('a' | 'e' | 'i' | 'o' | 'u', _) => return None,
        ('t', 'h') => "th",
        ('s', 'h') => "sh",
        ('c', 'h') => "ch",
        ('p', 'h') => "f",
        ('k', 'n') => "n",
        ('w', 'r') => "r",
        ('c', 'e' | 'i' | 'y') => "s",
        ('c', _) => "k",
        _ if first.is_ascii_alphabetic() => &word[..1],
        _ => return None,
    })
}

fn alliteration(doc: &Document, sentence: &Sentence, lex: &Lexicons, out: &mut Vec<Finding>) {
    let mut run: Option<(Span, &str)> = None;
    let mut seen = HashSet::new();
    let mut report = |run: Option<(Span, &str)>, count: usize| {
        if let Some((span, _)) = run
            && count >= 3
        {
            out.push(Finding {
                rule: "alliteration",
                message: format!("{count} words in a row open with the same sound"),
                span,
            });
        }
    };
    for word in sentence.words.iter().filter(|word| !lex.stopwords.contains(&word.lower)) {
        let sound = opening_sound(&word.lower);
        if let Some((span, previous)) = &mut run
            && sound == Some(*previous)
            && {
                let gap = doc.text(Span::new(span.end, word.span.start));
                gap.split_whitespace().nth(1).is_none() && !gap.contains([',', ';', ':', '"', '“', '”'])
            }
            && seen.insert(word.lower.as_str())
        {
            span.end = word.span.end;
            continue;
        }
        report(run, seen.len());
        seen.clear();
        run = sound.map(|sound| {
            seen.insert(word.lower.as_str());
            (word.span, sound)
        });
    }
    report(run, seen.len());
}

fn sticky(sentence: &Sentence, lex: &Lexicons, out: &mut Vec<Finding>) {
    let total = sentence.words.len() as u64;
    if total < 8 {
        return;
    }
    let glue = sentence.words.iter().filter(|word| lex.stopwords.contains(&word.lower)).count() as u64;
    if glue * 100 >= 75 * total {
        let percent = (glue * 100 + total / 2) / total;
        out.push(Finding {
            rule: "sticky-sentence",
            message: format!("{glue} of {total} words are common connecting words ({percent}%)."),
            span: sentence.span,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn quotes(doc: &Document, rule: Diagnostic) -> Vec<&str> {
        find(doc, &Lexicons::shared(), &[rule]).iter().map(|finding| doc.text(finding.span)).collect()
    }

    #[test]
    fn narration_excludes_spoken_words_and_resets_runs_at_line_breaks() {
        let text = "Then Élodie saw a thing. Suddenly she saw stuff.\nHowever he waited. Finally she left.";
        let mut doc = Document::mechanical("t", text, Format::Plain);
        assert_eq!(quotes(&doc, Diagnostic::Transitions), ["Suddenly", "Finally"]);
        assert_eq!(quotes(&doc, Diagnostic::VagueWords), ["thing", "stuff"]);
        doc.dialogue = vec![Span::new(text.find("Suddenly").unwrap(), text.find('\n').unwrap())];
        assert_eq!(quotes(&doc, Diagnostic::Transitions), ["Finally"]);
        assert_eq!(quotes(&doc, Diagnostic::VagueWords), ["thing"]);
    }

    #[test]
    fn marks_only_the_fourth_opening_of_a_mixed_pronoun_run() {
        let three = "He sat. She stood. They waited.";
        for (text, expected) in [
            (three.to_owned(), None),
            (format!("{three} We left."), Some("We")),
            (format!("{three} We left. I ran."), Some("We")),
            (format!("{three}\nWe left."), None),
            ("He sat. He stood. He waited. He left.".to_owned(), None),
        ] {
            let doc = Document::mechanical("t", text, Format::Plain);
            assert_eq!(quotes(&doc, Diagnostic::PronounOpenings), expected.as_slice());
        }
    }

    #[test]
    fn alliteration_needs_distinct_words_with_a_shared_opening_sound() {
        let text = "The sealed and sullen sunset. Silver, slowly sinking. Silver silver sinking. Cold copper keys.";
        let doc = Document::mechanical("t", text, Format::Plain);
        assert_eq!(quotes(&doc, Diagnostic::Alliteration), ["sealed and sullen sunset", "Cold copper keys"]);
    }

    #[test]
    fn sticky_thresholds_use_sentence_tokens_and_exact_source_spans() {
        for (text, marked) in [
            ("It was in and out of stone.", false),
            ("It was in and out of the hall.", true),
            ("It was in and out of the stone hall.", true),
            ("It was in the and of to at stone lantern cedar river.", false),
            ("It was in the and of to at by lantern cedar river.", true),
            ("It was in the and of to at by from cedar river.", true),
        ] {
            let doc = Document::mechanical("t", format!("Élodie fled. {text}"), Format::Plain);
            assert_eq!(quotes(&doc, Diagnostic::StickySentences), marked.then_some(text).as_slice());
        }
    }
}
