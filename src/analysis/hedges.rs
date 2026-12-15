use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;

/// Hedges, filler, intensifiers, and pacing crutches, each under its own rule name.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Hedges])
}

/// Every rule name the hedge list reports under.
pub fn is_hedge(rule: &str) -> bool {
    crate::lexicon::HedgeKind::ALL.iter().any(|kind| kind.rule() == rule)
}

/// "A little" before a noun gives its size: "a little girl".
pub(crate) fn literal_size(sentence: &crate::Sentence, hit: &str, next: usize) -> bool {
    hit == "a little" && sentence.words.get(next).is_some_and(|word| super::agreement::is_only_noun(&word.lower))
}
