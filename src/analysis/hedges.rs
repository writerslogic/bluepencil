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

/// Whether the words at `from..next` have another sense here than the list means.
pub(crate) fn other_use(sentence: &crate::Sentence, from: usize, hit: &str, next: usize) -> bool {
    let word = |at: usize| sentence.words.get(at).map_or("", |word| word.lower.as_str());
    let before = from.checked_sub(1).map_or("", word);
    let noun = |at| super::agreement::is_only_noun(word(at));
    match hit {
        // A size or a time: "a little girl", "a little narrow bed", "a little later".
        "a little" => noun(next) || super::agreement::is_quality(word(next)) && noun(next + 1) || word(next) == "later",
        // "Had just left" and "just inside the door" say when and where.
        "just" => {
            matches!(before, "had" | "has" | "have" | "having" | "i've" | "you've" | "we've" | "they've")
                || matches!(
                    word(next),
                    "above"
                        | "after"
                        | "before"
                        | "behind"
                        | "below"
                        | "beneath"
                        | "beyond"
                        | "inside"
                        | "outside"
                        | "within"
                )
        }
        "of course" => matches!(before, "matter" | "thing"),
        "rather" => word(next) == "than",
        // "The very idea", "his very soul". In "made her very desirous", "her" is who.
        "very" => match before {
            "her" => noun(next),
            "the" | "this" | "that" | "my" | "your" | "his" | "its" | "our" | "their" => {
                super::agreement::is_noun(word(next))
            }
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<String> {
        let doc = Document::parse("t", text, crate::Format::Plain);
        let found = crate::analysis::style::find(&doc, &Lexicons::default(), &[crate::Diagnostic::Hedges]);
        found.into_iter().map(|finding| finding.message).collect()
    }

    #[test]
    fn words_in_another_sense_are_not_hedges() {
        for text in [
            "They had just left the stall.",
            "He stood just inside the door.",
            "It came as a matter of course.",
            "It was a sigh rather than a word.",
            "She blushed at the very idea.",
            "It shook his very soul.",
            "He lay on a little narrow bed.",
            "She called a little later.",
        ] {
            assert!(found(text).is_empty(), "{text}: {:?}", found(text));
        }
        for (text, hit) in [
            ("It was just a dream.", "just"),
            ("Of course he left.", "of course"),
            ("He was rather tired.", "rather"),
            ("It made her very tired.", "very"),
            ("He saw the very best of them.", "very"),
            ("She was a little tired.", "a little"),
            ("He moved a little more.", "a little"),
        ] {
            assert_eq!(found(text), [hit], "{text}");
        }
    }
}
