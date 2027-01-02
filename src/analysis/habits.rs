//! Words the other style rules flag that a whole document leans on.

use foldhash::HashMap;
use std::hash::Hash;

use super::{Finding, style};
use crate::document::{Document, Paragraph};
use crate::lexicon::Lexicons;
use crate::{Diagnostic, Span};

pub(crate) const RULE: &str = "habit";

/// The diagnostics whose findings are counted.
pub(crate) const SOURCES: [Diagnostic; 3] = [Diagnostic::Adverbs, Diagnostic::Filter, Diagnostic::Hedges];

/// How often a word may be flagged, in a million words, before it counts as a habit: its rate in the
/// novel of 24 that uses it second most, or twice its rate in modern amateur stories if that is
/// higher. Sorted by word. `data/habit-limits.md` says how they were made.
const LIMITS: &[(&str, f64)] = include!("../../data/habit_limits.rs");

/// The limit for an adverb `LIMITS` leaves out because its own is lower.
pub const RAREST: f64 = 20.0;

/// Fewer uses, or a shorter document, say more about a scene than about a writer.
const LEAST_USES: usize = 5;
const LEAST_WORDS: usize = 1_000;

/// Where a word is first flagged, and how often.
#[derive(Debug, Clone, Copy)]
pub struct Uses {
    pub first: Span,
    pub count: usize,
    /// Whether the adverb rule flags it.
    pub adverb: bool,
    /// How much more often it stands inside a sentence with a capital than without: "at Fernly Park".
    named: isize,
    last: usize,
}

/// Counts each flagged word once for each place it stands, whatever number of rules flag it there.
#[derive(Default)]
pub(crate) struct Tally<W> {
    words: HashMap<W, Uses>,
    paragraph: Vec<(Span, W, bool)>,
}

impl<W: std::ops::Deref + Eq + Hash> Tally<W>
where
    W::Target: AsRef<str>,
{
    pub(crate) fn retained_bytes(&self) -> usize {
        self.words.capacity() * (size_of::<(W, Uses)>() + 1) + self.paragraph.capacity() * size_of::<(Span, W, bool)>()
    }

    /// Adds one paragraph's findings, as rule, word, and place, in any order. Paragraphs must come in
    /// reading order.
    pub(crate) fn add(
        &mut self,
        doc: &Document,
        paragraph: &Paragraph,
        findings: impl Iterator<Item = (&'static str, W, Span)>,
    ) {
        self.paragraph.extend(
            findings
                .filter(|(rule, ..)| style::diagnostic(rule).is_some_and(|source| SOURCES.contains(&source)))
                .map(|(rule, word, span)| (span, word, rule == "adverb")),
        );
        self.paragraph.sort_unstable_by(|a, b| (a.0, a.1.deref().as_ref(), a.2).cmp(&(b.0, b.1.deref().as_ref(), b.2)));
        for (span, word, adverb) in self.paragraph.drain(..) {
            let new = Uses { first: span, count: 0, adverb: false, named: 0, last: usize::MAX };
            let uses = self.words.entry(word).or_insert(new);
            uses.adverb |= adverb;
            if uses.last == span.start {
                continue;
            }
            uses.last = span.start;
            if names(doc, paragraph, span) {
                uses.named += 1;
                continue;
            }
            uses.named -= isize::from(doc.text(span).starts_with(char::is_lowercase));
            if uses.count == 0 {
                uses.first = span;
            }
            uses.count += 1;
        }
    }

    /// The words that are not mostly names. A capital at the start of a sentence says nothing.
    fn words(self) -> impl Iterator<Item = (W, Uses)> {
        self.words.into_iter().filter(|(_, uses)| uses.count > 0 && uses.named <= 0)
    }

    pub(crate) fn findings(self, words: usize) -> Vec<Finding> {
        if words < LEAST_WORDS {
            return Vec::new();
        }
        let mut found: Vec<_> = self
            .words()
            .filter(|(word, uses)| {
                uses.count >= LEAST_USES
                    && limit((**word).as_ref(), uses.adverb).is_some_and(|limit| {
                        // At the limit, chance alone would bring fewer than one document in a hundred here.
                        let expected = limit * words as f64 / 1e6;
                        uses.count as f64 >= expected + 2.33 * expected.sqrt() + 1.0
                    })
            })
            .map(|(word, uses)| Finding {
                rule: RULE,
                message: format!(
                    "\"{}\" appears {} times, more often than in 23 of 24 published novels",
                    (*word).as_ref(),
                    uses.count
                ),
                span: uses.first,
            })
            .collect();
        found.sort_unstable_by_key(|finding| finding.span);
        found
    }
}

/// The word a habit is about.
pub(crate) fn word(message: &str) -> Option<&str> {
    message.strip_prefix('"')?.split_once('"').map(|(word, _)| word)
}

/// Words a writer adds to a list have no limit, since nobody counted them in the novels.
fn limit(word: &str, adverb: bool) -> Option<f64> {
    match LIMITS.binary_search_by_key(&word, |(word, _)| word) {
        Ok(at) => Some(LIMITS[at].1),
        Err(_) => adverb.then_some(RAREST),
    }
}

/// Whether a capital inside a sentence makes the word part of a name: "at Fernly Park", not "and I
/// suppose".
fn names(doc: &Document, paragraph: &Paragraph, span: Span) -> bool {
    let text = doc.text(span);
    if !text.starts_with(char::is_uppercase)
        || text.strip_prefix('I').is_some_and(|rest| !rest.starts_with(char::is_alphabetic))
    {
        return false;
    }
    let i = paragraph.sentence_partition_point(|s| s.end <= span.start);
    i == paragraph.sentence_count()
        || doc.sentence(paragraph, i).words.first().is_none_or(|w| w.span.start != span.start)
}

/// How often each word is flagged, for making the limits.
pub fn uses(doc: &Document, lex: &Lexicons) -> Vec<(String, Uses)> {
    let found = style::find(doc, lex, &SOURCES);
    let mut uses: Vec<_> = tally(doc, &found).words().map(|(word, uses)| (word.to_owned(), uses)).collect();
    uses.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    uses
}

pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    tally(doc, &style::find(doc, lex, &SOURCES)).findings(doc.word_count())
}

fn tally<'a>(doc: &Document, found: &'a [Finding]) -> Tally<&'a str> {
    let mut tally = Tally::default();
    let mut rest = found;
    for paragraph in &doc.paragraphs {
        let (inside, after) = rest.split_at(rest.partition_point(|finding| finding.span.start < paragraph.span.end));
        tally.add(doc, paragraph, inside.iter().map(|f| (f.rule, f.message.as_str(), f.span)));
        rest = after;
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn overlapping_rules_count_once_and_release_duplicate_message_references() {
        let doc = Document::mechanical("t", "Dryly.", crate::Format::Plain);
        let word: Arc<str> = Arc::from("dryly");
        let hits = ["adverb", "filter"].into_iter().map(|rule| (rule, Arc::clone(&word), Span::new(0, 5)));
        let mut tally = Tally::default();
        tally.add(&doc, &doc.paragraphs[0], hits);
        assert_eq!(Arc::strong_count(&word), 2);
        let (_, uses) = tally.words().next().unwrap();
        assert_eq!(uses.count, 1);
        assert!(uses.adverb);
    }

    #[test]
    fn a_quoted_first_word_is_still_a_sentence_opener() {
        let text = "Élodie waited.\n\nHe saw Iris. “Quietly,” he said, “and I suppose you know why.”";
        let doc = Document::mechanical("t", text, crate::Format::Plain);
        let paragraph = doc.paragraphs.last().unwrap();
        let named = |phrase: &str| {
            let start = text.find(phrase).unwrap();
            names(&doc, paragraph, Span::new(start, start + phrase.len()))
        };
        assert!(named("Iris"));
        assert!(!named("Quietly"));
        assert!(!named("I suppose"));
    }
}
