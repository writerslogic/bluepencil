//! Words written for one they sound like: "its a pity", "more then ten", "free reign".
//!
//! Set before measuring: at most one false alarm per million words of published fiction. In 370
//! unseen stories (4.3 million words) there were 3, and 5 true findings, judged by an agent and not
//! by a person. What it catches in drafts is not measured.

use std::sync::OnceLock;

use super::Finding;
use crate::document::{Document, Sentence, Word};
use crate::lexicon::{PhraseSet, Start};
use crate::span::Span;

pub(super) const PRONOUNS: &[&str] = &["he", "she", "they", "i", "we", "it"];
/// Words before "then" that call for "than".
const COMPARATIVES: &[&str] = &[
    "bigger", "better", "fewer", "greater", "larger", "less", "more", "older", "other", "rather", "smaller", "taller",
    "worse", "younger",
];
const LOOSE_OBJECTS: &[&str] = &["job", "mind", "temper", "way"];
/// Words that a verb in its plain form follows.
const BEFORE_LOSE: &[&str] = &[
    "and", "can", "can't", "cannot", "could", "didn't", "don't", "i", "may", "might", "must", "never", "not", "or",
    "should", "they", "to", "we", "will", "won't", "would", "you",
];
const POSSESSIVES: &[&str] = &["her", "his", "my", "their", "your"];
const MIXED_UP: &[(&str, &str)] = &[
    ("free reign", "rein"),
    ("reign {her|him|it|them|you} in", "rein"),
    ("reign in {poss} {anger|enthusiasm|horse|imagination|temper}", "rein"),
    ("peaked {whose} {attention|curiosity|interest}", "piqued"),
    ("peeked {whose} {attention|curiosity|interest}", "piqued"),
    ("baited breath", "bated"),
    ("tow the line", "toe"),
    ("deep seeded", "seated"),
    ("wet {poss} appetite", "whet"),
    ("slight of hand", "sleight"),
    ("intensive purposes", "intents and"),
    ("nip {it|that|this} in the butt", "bud"),
    ("shutter to think", "shudder"),
    ("{wreck|reek} havoc", "wreak havoc"),
    ("mute point", "moot"),
    ("sneak peak", "peek"),
    ("beckon call", "beck and"),
    ("without further adieu", "ado"),
    ("by a {hair's|hairs|hare's} breath", "breadth"),
    ("poured over the {book|books|diary|documents|file|files|letters|map|maps|notes|pages|papers|reports}", "pored"),
    ("bare with me", "bear"),
    ("bear {feet|hands}", "bare"),
    ("piece of mind", "peace"),
    ("grizzly {death|discovery|murder|scene|sight}", "grisly"),
    ("horse {voice|whisper}", "hoarse"),
    ("{hit|slammed on} the breaks", "brakes"),
    ("illicit a {reaction|response}", "elicit"),
    ("a waist of time", "waste"),
    ("{bolt|flash} of lightening", "lightning"),
    ("lightening {bolt|flashed|strike|struck}", "lightning"),
    ("{rapped|wrapped} attention", "rapt attention"),
    ("unphased", "unfazed"),
    ("{doesn't|didn't|don't|not} phase {her|him|me|them|us}", "faze"),
    ("on tender hooks", "tenterhooks"),
    ("eek out a living", "eke"),
    ("site for sore eyes", "sight"),
    ("extract revenge", "exact"),
    ("by in large", "and"),
    ("one in the same", "and"),
];

/// Whether only white space separates the two words.
fn touching(doc: &Document, first: &Word, second: &Word) -> bool {
    doc.text(Span::new(first.span.end, second.span.start)).chars().all(char::is_whitespace)
}

/// Whether nothing but punctuation follows `word` in its sentence.
fn ends_clause(doc: &Document, sentence: &Sentence, word: &Word) -> bool {
    doc.text(Span::new(word.span.end, sentence.span.end))
        .trim_start()
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric())
}

/// Whether the word is a pronoun run together with its verb, which opens a clause of its own:
/// "better then we're leaving".
fn opens_clause(word: &Word) -> bool {
    word.lower.as_str().split_once(['\'', '\u{2019}']).is_some_and(|(pronoun, _)| PRONOUNS.contains(&pronoun))
}

/// Whether the word can follow "have": "seen", "opened".
fn participle(word: &str) -> bool {
    matches!(
        word,
        "become"
            | "begun"
            | "brought"
            | "come"
            | "done"
            | "felt"
            | "found"
            | "gone"
            | "got"
            | "had"
            | "heard"
            | "kept"
            | "known"
            | "left"
            | "let"
            | "lost"
            | "made"
            | "put"
            | "run"
            | "said"
            | "thought"
            | "told"
            | "won"
    ) || word.len() > 3 && (word.ends_with("ed") || word.ends_with("en"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    All,
    Independent,
    Speech,
}

fn confused(doc: &Document, sentence: &Sentence, at: usize, pass: Pass) -> Option<(usize, &'static str)> {
    let words = &sentence.words;
    let word = &words[at];
    let lower = word.lower.as_str();
    let modal = matches!(lower, "should" | "could" | "would" | "must");
    if (modal && pass == Pass::Independent) || (!modal && pass == Pass::Speech) {
        return None;
    }
    if lower == "alot" {
        return Some((at, "a lot"));
    }
    let next = words.get(at + 1).filter(|next| touching(doc, word, next))?;
    let after = next.lower.as_str();
    let second = words.get(at + 2).filter(|w| touching(doc, next, w));
    let previous = at.checked_sub(1).map_or("", |i| words[i].lower.as_str());
    let meant = match (lower, after) {
        (first, "then")
            if COMPARATIVES.contains(&first)
                && !(first == "more" && matches!(previous, "no" | "once" | "any" | "some"))
                && !(first == "other" && matches!(previous, "the" | "each"))
                && second.is_some_and(|w| !opens_clause(w) && !matches!(w.lower.as_str(), "and" | "but" | "or")) =>
        {
            "than"
        }
        ("their", "is" | "are" | "was" | "were") => "there",
        ("there", "own") => "their",
        ("your", "welcome") if ends_clause(doc, sentence, next) => "you're",
        // "Your going to Nevada matters" has a noun in it.
        ("your", "going")
            if second.is_some_and(|w| w.lower.as_str() == "to")
                && !matches!(previous, "about" | "by" | "for" | "of" | "on" | "with")
                && words.get(at + 3).is_some_and(|w| {
                    doc.text(w.span).starts_with(char::is_lowercase) && !matches!(w.lower.as_str(), "a" | "an" | "the")
                }) =>
        {
            "you're"
        }
        (
            "its",
            "a" | "an" | "the" | "been" | "for" | "me" | "you" | "him" | "us" | "them" | "because" | "just" | "really"
            | "too" | "so" | "okay" | "gonna",
        ) => "it's",
        ("its", "going") if second.is_some_and(|w| w.lower.as_str() == "to") => "it's",
        ("it's", "own") => "its",
        // In speech it may be how the character talks; "might" is also a noun.
        (_, "of")
            if modal && second.is_some_and(|w| participle(w.lower.as_str())) && !doc.overlaps_dialogue(word.span) =>
        {
            "have"
        }
        ("to", "much" | "many")
            if matches!(previous, "is" | "was" | "be" | "far" | "way" | "all") && ends_clause(doc, sentence, next) =>
        {
            "too"
        }
        ("loose", first)
            if POSSESSIVES.contains(&first)
                // "Shake loose his mind" is not a slip.
                && BEFORE_LOSE.contains(&previous)
                && second.is_some_and(|w| LOOSE_OBJECTS.contains(&w.lower.as_str())) =>
        {
            "lose"
        }
        _ => return None,
    };
    Some((at + 1, meant))
}

pub(crate) fn observe(doc: &Document, sentence: &Sentence, out: &mut Vec<Finding>) {
    observe_pass(doc, sentence, out, Pass::All);
}

/// Usage findings that do not depend on a speaker's choice of words.
pub(crate) fn observe_independent(doc: &Document, sentence: &Sentence, out: &mut Vec<Finding>) {
    observe_pass(doc, sentence, out, Pass::Independent);
}

/// Modal slips in narration, assessed once speech coverage is available.
pub(crate) fn observe_speech(doc: &Document, sentence: &Sentence, out: &mut Vec<Finding>) {
    observe_pass(doc, sentence, out, Pass::Speech);
}

fn observe_pass(doc: &Document, sentence: &Sentence, out: &mut Vec<Finding>, pass: Pass) {
    static LIST: OnceLock<PhraseSet> = OnceLock::new();
    let list = (pass != Pass::Speech).then(|| {
        LIST.get_or_init(|| {
            PhraseSet::from_list(MIXED_UP.iter().map(|(phrase, _)| *phrase)).expect("the phrases above parse")
        })
    });
    let mut next = 0;
    for (at, word) in sentence.words.iter().enumerate() {
        let (span, meant) = if at >= next
            && let Some(hit) = list.and_then(|list| list.match_at(Start::new(&doc.prose, sentence, at)))
        {
            next = hit.next;
            let (_, meant) = MIXED_UP.iter().find(|(pattern, _)| *pattern == hit.entry).expect("a listed phrase");
            (hit.span, *meant)
        } else if let Some((last, meant)) = confused(doc, sentence, at, pass) {
            (Span::new(word.span.start, sentence.words[last].span.end), meant)
        } else {
            continue;
        };
        out.push(Finding {
            rule: "homonym",
            message: format!("\"{}\" may be a mistake involving \"{meant}\"", doc.text(span)),
            span,
        });
    }
}

/// Every word or set phrase that looks written for another, in document order.
pub fn find(doc: &Document) -> Vec<Finding> {
    let mut findings = Vec::new();
    for sentence in doc.sentences() {
        observe(doc, sentence, &mut findings);
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::find;
    use crate::{Document, Format};

    fn found(text: &str) -> Vec<String> {
        let doc = Document::parse("t".to_string(), text.to_string(), Format::Markdown);
        find(&doc).into_iter().map(|f| doc.text(f.span).to_string()).collect()
    }

    #[test]
    fn marks_a_word_that_cannot_stand_where_it_does() {
        assert_eq!(found("Get your boots. Its for me."), ["Its for"]);
        assert_eq!(found("It was more then he had hoped."), ["more then"]);
        assert_eq!(found("Your going to need a coat."), ["Your going"]);
        assert_eq!(
            found("It had peaked his interest and given her free reign."),
            ["peaked his interest", "free reign"]
        );
    }

    #[test]
    fn leaves_the_same_words_where_they_belong() {
        for text in [
            "The dog had lost its collar and its own bowl.",
            "Your going to Nevada matters to me.",
            "They looked at each other then filed out.",
            "He gave what he could of comfort.",
            "He tried to shake loose his mind.",
            "It piqued his interest at its peak, in the reign of the king.",
        ] {
            assert!(found(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn only_modal_slips_wait_for_speech_coverage() {
        let text = "Élodie could of gone. Its for me. He would of left with free reign.";
        let mut doc = Document::mechanical("t", text, Format::Plain);
        let spoken = text.find("would").unwrap();
        doc.dialogue = vec![crate::Span::new(spoken, spoken + "would of left".len())];
        let mut split = Vec::new();
        for sentence in doc.sentences() {
            super::observe_independent(&doc, sentence, &mut split);
        }
        let quotes = |items: &[crate::Finding]| items.iter().map(|f| doc.text(f.span)).collect::<Vec<_>>();
        assert_eq!(quotes(&split), ["Its for", "free reign"]);
        for sentence in doc.sentences() {
            super::observe_speech(&doc, sentence, &mut split);
        }
        split.sort_by_key(|finding| finding.span);
        assert_eq!(quotes(&split), ["could of", "Its for", "free reign"]);
        assert_eq!(quotes(&split), quotes(&find(&doc)));
    }
}
