use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;
use crate::span::Span;

const BE_VERBS: &[&str] = &["am", "is", "are", "was", "were", "be", "being", "been"];
const ADJECTIVAL_PARTICIPLES: &[&str] = &[
    "bored",
    "concerned",
    "confused",
    "excited",
    "exhausted",
    "interested",
    "pleased",
    "satisfied",
    "tired",
    "worried",
];

/// A past participle by regular `-ed` inflection, filtered for the common false
/// positives that end in `-ed` but are not verbs in this position (`bed`, `red`,
/// `naked`-style adjectives are caught by length, not this list).
fn is_regular_participle(word: &str) -> bool {
    word.len() > 3 && word.ends_with("ed")
}

fn is_participle(word: &str, lex: &Lexicons) -> bool {
    lex.irregular_participles.contains(word) || is_regular_participle(word)
}

/// `be`-verb followed by a past participle, with at most one intervening adverb
/// (`was quickly forgotten`), the standard heuristic passive-voice construction.
/// Common participles used as state adjectives are skipped unless a `by` clause
/// follows; the remaining ambiguity needs a part-of-speech tagger to resolve.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    find_sentences(doc.sentences(), lex)
}

pub(crate) fn find_sentences<'a>(sentences: impl Iterator<Item = &'a crate::Sentence>, lex: &Lexicons) -> Vec<Finding> {
    let mut out = Vec::new();
    for sentence in sentences {
        let mut i = 0;
        while i < sentence.words.len() {
            if let Some((finding, end)) = match_at(&sentence.words, i, lex) {
                out.push(finding);
                i = end;
            } else {
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn match_at(words: &[crate::Word], i: usize, lex: &Lexicons) -> Option<(Finding, usize)> {
    if !BE_VERBS.contains(&words[i].lower.as_str()) {
        return None;
    }
    let mut j = i + 1;
    if j < words.len() && words[j].lower.ends_with("ly") && !is_participle(&words[j].lower, lex) {
        j += 1;
    }
    if j >= words.len() || !is_participle(&words[j].lower, lex) {
        return None;
    }
    if ADJECTIVAL_PARTICIPLES.contains(&words[j].lower.as_str())
        && words.get(j + 1).is_none_or(|word| word.lower.as_str() != "by")
    {
        return None;
    }
    let mut end = j;
    if words.get(end + 1).is_some_and(|w| w.lower.as_str() == "by") {
        end += 1;
    }
    let mut message = String::new();
    for (index, w) in words[i..=end].iter().enumerate() {
        if index > 0 {
            message.push(' ');
        }
        message.push_str(&w.lower);
    }
    Some((Finding { rule: "passive", message, span: Span::new(words[i].span.start, words[end].span.end) }, end + 1))
}
