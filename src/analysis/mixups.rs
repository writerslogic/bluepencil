//! Words written for one they sound like: "its a pity", "more then ten", "free reign".
//!
//! Set before measuring: at most one false alarm per million words of published fiction. In 370
//! unseen stories (4.3 million words) there were 3, and 5 true findings, judged by an agent and not
//! by a person. What it catches in drafts is not measured.

use std::sync::OnceLock;

use super::Finding;
use crate::lexicon::{PhraseSet, Start};
use crate::span::Span;
use crate::{Document, SentenceRef, WordRef};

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

fn phrases() -> &'static PhraseSet {
    static LIST: OnceLock<PhraseSet> = OnceLock::new();
    LIST.get_or_init(|| {
        PhraseSet::from_list(MIXED_UP.iter().map(|(phrase, _)| *phrase)).expect("the phrases above parse")
    })
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Opening {
    phrase: Option<crate::lexicon::Bucket>,
    confused: bool,
}

impl Opening {
    pub(crate) fn classify(lower: &str, key: &str) -> Self {
        let phrase = phrases().bucket(key);
        let confused = matches!(
            lower,
            "alot"
                | "their"
                | "there"
                | "your"
                | "its"
                | "it's"
                | "should"
                | "could"
                | "would"
                | "must"
                | "to"
                | "loose"
        ) || COMPARATIVES.contains(&lower);
        Self { phrase, confused }
    }
}

/// Whether only white space separates the two words.
fn touching(doc: &Document, first: WordRef<'_>, second: WordRef<'_>) -> bool {
    doc.prose[first.span.end..second.span.start].chars().all(char::is_whitespace)
}

/// Whether nothing but punctuation follows `word` in its sentence.
fn ends_clause(doc: &Document, sentence: SentenceRef<'_>, word: WordRef<'_>) -> bool {
    doc.prose[word.span.end..sentence.span.end].trim_start().chars().next().is_none_or(|c| !c.is_alphanumeric())
}

/// Whether the word is a pronoun run together with its verb, which opens a clause of its own:
/// "better then we're leaving".
fn opens_clause(word: WordRef<'_>) -> bool {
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

fn confused(
    doc: &Document,
    sentence: SentenceRef<'_>,
    at: usize,
    word: WordRef<'_>,
) -> Option<(Span, &'static str, Option<Span>)> {
    let words = sentence.words;
    let lower = word.lower.as_str();
    if lower == "alot" {
        return Some((word.span, "a lot", None));
    }
    let next = words.get(at + 1).filter(|&next| touching(doc, word, next))?;
    let span = Span::new(word.span.start, next.span.end);
    let after = next.lower.as_str();
    let second = words.get(at + 2).filter(|&w| touching(doc, next, w));
    let previous = at.checked_sub(1).map_or("", |i| words.at(i).lower.as_str());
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
                    w.span.slice(&doc.prose).starts_with(char::is_lowercase)
                        && !matches!(w.lower.as_str(), "a" | "an" | "the")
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
        ("should" | "could" | "would" | "must", "of") if second.is_some_and(|w| participle(w.lower.as_str())) => {
            return Some((span, "have", Some(word.span)));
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
    Some((span, meant, None))
}

pub(crate) fn observe(doc: &Document, sentence: SentenceRef<'_>, out: &mut Vec<Finding>) {
    candidates(doc, sentence, |finding, trigger| {
        if trigger.is_none_or(|span| !doc.overlaps_dialogue(span)) {
            out.push(finding);
        }
    });
}

/// Emit in reading order. Only a modal's own span determines whether speech suppresses the finding.
pub(crate) fn candidates(doc: &Document, sentence: SentenceRef<'_>, emit: impl FnMut(Finding, Option<Span>)) {
    candidates_in(doc, sentence, 0..sentence.words.len(), &mut 0, emit);
}

pub(crate) fn candidates_in(
    doc: &Document,
    sentence: SentenceRef<'_>,
    words: std::ops::Range<usize>,
    next: &mut usize,
    mut emit: impl FnMut(Finding, Option<Span>),
) {
    let list = phrases();
    for (i, sym) in sentence.words.slice(words.clone()).symbols().enumerate() {
        let at = words.start + i;
        let opening = doc.mixup_start(sym);
        let (span, meant, trigger) = if at >= *next
            && let Some(bucket) = opening.phrase
            && let Some(hit) = list.match_at(Start::indexed(&doc.prose, sentence, at, bucket))
        {
            *next = hit.next;
            let (_, meant) = MIXED_UP.iter().find(|(pattern, _)| *pattern == hit.entry).expect("a listed phrase");
            (hit.span, *meant, None)
        } else if opening.confused
            && let Some(candidate) = confused(doc, sentence, at, sentence.words.at(at))
        {
            candidate
        } else {
            continue;
        };
        let message = format!(
            "\"{}\" may be a mistake involving \"{meant}\"",
            crate::text::normalize::visible(span.slice(&doc.prose))
        );
        emit(Finding { rule: "homonym", message, span }, trigger);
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
        assert_eq!(found("Free choice, free reign. Its owner said its for me."), ["free reign", "its for"]);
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
        let of = text.find("of").unwrap();
        let spoken = text.find("would").unwrap();
        doc.dialogue = vec![crate::Span::new(of, of + 2), crate::Span::new(spoken, text.len())];
        let mut split = Vec::new();
        let mut conditional = Vec::new();
        let mut raw = Vec::new();
        for sentence in doc.sentences() {
            super::candidates(&doc, sentence, |finding, trigger| {
                raw.push((doc.text(finding.span), trigger.map(|s| doc.text(s))));
                if let Some(trigger) = trigger {
                    conditional.push((finding, trigger));
                } else {
                    split.push(finding);
                }
            });
        }
        assert_eq!(
            raw,
            [("could of", Some("could")), ("Its for", None), ("would of", Some("would")), ("free reign", None)]
        );
        let quotes = |items: &[crate::Finding]| items.iter().map(|f| doc.text(f.span)).collect::<Vec<_>>();
        assert_eq!(quotes(&split), ["Its for", "free reign"]);
        split.extend(conditional.into_iter().filter(|(_, span)| !doc.overlaps_dialogue(*span)).map(|(f, _)| f));
        split.sort_by_key(|finding| finding.span);
        assert_eq!(quotes(&split), ["could of", "Its for", "free reign"]);
        assert_eq!(quotes(&split), quotes(&find(&doc)));
    }
}
