use super::Finding;
use crate::lexicon::Lexicons;
use crate::span::Span;
use crate::{Document, Words};

pub(super) const BE_VERBS: &[&str] = &["am", "is", "are", "was", "were", "be", "being", "been"];
/// The participles among words ending in `-eed`; the rest are `indeed`, `need`, `speed`.
const EED_PARTICIPLES: &[&str] = &["agreed", "decreed", "freed", "guaranteed", "refereed"];

/// A past participle by regular `-ed` inflection, filtered for the common false
/// positives that end in `-ed` but are not verbs in this position.
fn is_regular_participle(word: &str) -> bool {
    word.len() > 3 && word.ends_with("ed") && (!word.ends_with("eed") || EED_PARTICIPLES.contains(&word))
}

fn is_participle(word: &str, lex: &Lexicons) -> bool {
    lex.irregular_participles.contains(word) || is_regular_participle(word)
}

/// `be`-verb followed by a past participle, with at most one intervening adverb
/// (`was quickly forgotten`), the standard heuristic passive-voice construction.
/// Participles that usually name a state are skipped unless a `by` clause follows, and
/// intransitive ones ("was gone") are not listed as participles at all; the remaining ambiguity needs a part-of-speech tagger to resolve.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Passive])
}

pub(super) fn after_be(words: Words<'_>, i: usize, lex: &Lexicons) -> Option<(Finding, usize)> {
    let first = words.at(i);
    let mut j = i + 1;
    let mut participle = words.get(j)?.lower.as_str();
    if participle.ends_with("ly") && !is_participle(participle, lex) {
        j += 1;
        participle = words.get(j)?.lower.as_str();
    }
    if !is_participle(participle, lex) {
        return None;
    }
    let next = words.get(j + 1).map(|word| word.lower.as_str());
    let state = |entry: &str| lex.adjectival_participles.contains(entry);
    if next != Some("by") && (state(participle) || next.is_some_and(|next| state(&format!("{participle} {next}")))) {
        return None;
    }
    let end = j + usize::from(next == Some("by"));
    let mut message = String::new();
    for (index, w) in words.slice(i..=end).enumerate() {
        if index > 0 {
            message.push(' ');
        }
        message.push_str(w.lower);
    }
    let span = Span::new(first.span.start, words.at(end).span.end);
    Some((Finding { rule: "passive", message, span }, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_and_intransitives_are_not_passive() {
        let lex = Lexicons::default();
        let found = |text: &str| {
            find(&Document::parse("t", text.to_owned(), crate::Format::Plain), &lex)
                .into_iter()
                .map(|f| f.message)
                .collect::<Vec<_>>()
        };
        assert_eq!(found("The door was quickly opened."), ["was quickly opened"]);
        assert_eq!(found("The glass was broken by Mara."), ["was broken by"]);
        assert_eq!(found("He was surprised by the noise."), ["was surprised by"]);
        assert_eq!(found("The slaves were freed."), ["were freed"]);
        assert_eq!(found("The form was filled in. He was found in the hall."), ["was filled", "was found"]);
        for text in [
            "She was gone.",
            "Night was fallen and he had slept.",
            "She had been gone an hour.",
            "He was surprised.",
            "He was used to the cold.",
            "The room was filled with smoke.",
            "They were supposed to leave.",
            "It was indeed a fine day.",
        ] {
            assert!(found(text).is_empty(), "{text}: {:?}", found(text));
        }
    }
}
