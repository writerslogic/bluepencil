use super::Finding;
use crate::lexicon::Lexicons;
use crate::{Document, SentenceRef, WordRef};

/// Hedges, filler, intensifiers, and pacing crutches, each under its own rule name.
pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Hedges])
}

/// Every rule name the hedge list reports under.
pub fn is_hedge(rule: &str) -> bool {
    crate::lexicon::HedgeKind::ALL.iter().any(|kind| kind.rule() == rule)
}

/// Whether the words at `from..next` have another sense here than the list means.
pub(crate) fn other_use(prose: &str, sentence: SentenceRef<'_>, from: usize, hit: &str, next: usize) -> bool {
    let word = |at: usize| sentence.words.get(at).map_or("", |word| word.lower.as_str());
    let before = from.checked_sub(1).map_or("", word);
    let noun = |at| super::agreement::is_only_noun(word(at));
    match hit {
        // A size or a time: "a little girl", "a little narrow bed", "a little later".
        "a little" => noun(next) || super::agreement::is_quality(word(next)) && noun(next + 1) || word(next) == "later",
        // "Had just left", "just then", "just inside the door", and "just enough" say when, where,
        // and how much. "A just division" is a fair one.
        "just" => {
            matches!(
                before,
                "had" | "has" | "have" | "having" | "i've" | "you've" | "we've" | "they've" | "a" | "the" | "only"
            ) || before == "and" && noun(next)
                // "Just as he left", not "just as tall as he was".
                || word(next) == "as" && !(next + 2..next + 4).any(|at| word(at) == "as")
                || matches!(
                    word(next),
                    "above"
                        | "across"
                        | "after"
                        | "before"
                        | "behind"
                        | "below"
                        | "beneath"
                        | "beyond"
                        | "enough"
                        | "inside"
                        | "now"
                        | "outside"
                        | "over"
                        | "past"
                        | "so"
                        | "then"
                        | "under"
                        | "visible"
                        | "when"
                        | "within"
                        | "yet"
                        | "arriving"
                        | "been"
                        | "beginning"
                        | "coming"
                        | "leaving"
                        | "returned"
                        | "returning"
                        | "rising"
                        | "setting"
                        | "starting"
                )
        }
        "of course" => matches!(before, "matter" | "thing"),
        // "Frankly, no" is a comment. "He looked frankly at me" says how.
        "frankly" => !sentence.words.get(next).is_some_and(|next| {
            sentence.words.get(from).is_some_and(|word| prose[word.span.end..next.span.start].starts_with(','))
        }),
        "rather" => {
            let than = sentence.words.skip(next).take(10).position(|w| w.lower.as_str() == "than");
            let compared = |word: &str| matches!(word, "more" | "less" | "worse" | "other") || word.ends_with("er");
            let preferred = matches!(before, "would" | "had") || before.ends_with("'d") || before.ends_with("’d");
            preferred && !matches!(word(next), "a" | "an")
                || than.is_some_and(|than| !(next..next + than).any(|at| compared(word(at))))
        }
        // "Took him seriously"
        "seriously" => {
            (from.saturating_sub(4)..from).any(|at| matches!(word(at), "take" | "takes" | "taken" | "taking" | "took"))
        }
        // "The very idea", "his very soul". In "made her very desirous", "her" is who.
        "very" => match before {
            "her" => noun(next),
            "the" | "this" | "that" | "my" | "your" | "his" | "its" | "our" | "their" | "whose" => {
                let chosen = |word: &str| word.ends_with("st") || matches!(word, "few" | "same");
                super::agreement::is_noun(word(next))
                    || word(next) == "opposite"
                    || word(next + 1) == "of" && !chosen(word(next))
            }
            _ => false,
        },
        _ => false,
    }
}

/// Whether the word at `at` belongs to a name or a title inside the sentence: "Ernest Lilly",
/// "the Very Young Man".
pub(crate) fn in_name(prose: &str, sentence: SentenceRef<'_>, at: usize) -> bool {
    if at == 0 {
        return false;
    }
    let word = sentence.words.at(at);
    let previous = sentence.words.at(at - 1);
    let titled = |word: WordRef<'_>| {
        let mut chars = prose[word.span.start..word.span.end].chars();
        chars.next().is_some_and(char::is_uppercase) && chars.next().is_some_and(char::is_lowercase)
    };
    let beside = |left: WordRef<'_>, right: WordRef<'_>| prose[left.span.end..right.span.start] == *" ";
    titled(word)
        && beside(previous, word)
        && (titled(previous) || sentence.words.get(at + 1).is_some_and(|next| beside(word, next) && titled(next)))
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
            "Just then it rained.",
            "He had just enough.",
            "Just as he left it rained.",
            "They were just beginning to look up.",
            "It was a just division of the land.",
            "He would rather not say.",
            "He talked rather to himself than to us.",
            "She never took him seriously.",
            "He looked frankly into her eyes.",
            "It was the very opposite of tact.",
            "It came in the very dead of night.",
            "“To travel,” said the Very Young Man.",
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
            ("It was just as silly as the rest.", "just"),
            ("He was rather taller than his son.", "rather"),
            ("Frankly, he was late.", "frankly"),
            ("He was seriously late.", "seriously"),
        ] {
            assert_eq!(found(text), [hit], "{text}");
        }
    }
}
