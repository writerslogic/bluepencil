use super::Finding;
use crate::document::Document;
use crate::lexicon::Lexicons;
use crate::span::Span;

const BE_VERBS: &[&str] = &["am", "is", "are", "was", "were", "be", "being", "been"];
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
    let participle = words[j].lower.as_str();
    let next = words.get(j + 1).map(|word| word.lower.as_str());
    let state = |entry: &str| lex.adjectival_participles.contains(entry);
    if next != Some("by") && (state(participle) || next.is_some_and(|next| state(&format!("{participle} {next}")))) {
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
