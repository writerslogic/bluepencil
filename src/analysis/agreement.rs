//! Finite English agreement over bounded subject readings in the shared token stream.

use crate::{Document, Paragraph, SentenceRef, Span, WordRef, Words};

mod lattice;
mod model;

pub use lattice::{
    AgreementController, AgreementExplanation, AgreementNumber, AgreementOutcome, AgreementPerson, AgreementReading,
    AgreementRelation, AgreementRole, AgreementStrategy,
};
pub(crate) use lattice::{check, explain};

pub(crate) const RULE: &str = "subject-verb-agreement";
const WINDOW: usize = 24;
const MAX_GAP: usize = 96;
type Lexeme = (&'static str, u16, &'static str);
const LEXICON: &[Lexeme] = include!("../../data/agreement_lexicon.rs");
const INDEX: [(u16, u16); 26 * 27] = lexicon_index();
const SINGULAR: u16 = 1;
const PLURAL: u16 = 2;
const ADJECTIVE: u16 = 4;
const ADVERB: u16 = 8;
const FINITE: u16 = 16;
const THIRD_VERB: u16 = 32;
const USUALLY_NOUN: u16 = 64;
const PROPER: u16 = 128;
const PARTICIPLE: u16 = 256;
const PAST: u16 = 512;

const fn bucket(word: &str) -> Option<usize> {
    match word.as_bytes() {
        [first @ b'a'..=b'z'] => Some((*first - b'a') as usize * 27),
        [first @ b'a'..=b'z', second @ b'a'..=b'z', ..] => {
            Some((*first - b'a') as usize * 27 + (*second - b'a') as usize + 1)
        }
        _ => None,
    }
}

const fn lexicon_index() -> [(u16, u16); 26 * 27] {
    assert!(LEXICON.len() <= u16::MAX as usize);
    let mut index = [(0, 0); 26 * 27];
    let mut i = 0;
    while i < LEXICON.len() {
        if let Some(bucket) = bucket(LEXICON[i].0) {
            if index[bucket].1 == 0 {
                index[bucket].0 = i as u16;
            }
            index[bucket].1 = (i + 1) as u16;
        }
        i += 1;
    }
    index
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Person {
    First,
    Third,
    Other,
}

pub(crate) fn is_adjective(word: &str) -> bool {
    let flags = tags(word);
    flags & ADJECTIVE != 0 && flags & USUALLY_NOUN == 0
}

/// An adjective that cannot also say where, how far, or how hard: "tired", not "out" or "straight".
pub(crate) fn is_quality(word: &str) -> bool {
    is_adjective(word)
        && !preposition(word)
        && !matches!(
            word,
            "away"
                | "back"
                | "close"
                | "down"
                | "far"
                | "fast"
                | "first"
                | "forward"
                | "further"
                | "hard"
                | "less"
                | "long"
                | "longer"
                | "more"
                | "most"
                | "much"
                | "only"
                | "out"
                | "right"
                | "round"
                | "sharp"
                | "straight"
                | "up"
        )
}

pub(crate) fn is_participle(word: &str) -> bool {
    tags(word) & (PARTICIPLE | PAST) != 0 || word.ends_with("ed")
}

/// A word that can name a thing and does not describe one.
pub(crate) fn is_noun(word: &str) -> bool {
    tags(word) & (SINGULAR | PLURAL) != 0 && !is_adjective(word)
}

pub(crate) fn is_only_noun(word: &str) -> bool {
    let flags = tags(word);
    flags & (SINGULAR | PLURAL) != 0 && flags & (ADJECTIVE | ADVERB | PARTICIPLE) == 0
}

#[derive(Clone, Copy)]
struct Subject {
    head: Span,
    person: Option<Person>,
}

#[derive(Clone, Copy)]
enum Verb {
    Be,
    Was,
    Have,
    Do,
    Lexical(&'static str),
}

impl Verb {
    fn at(word: &str) -> Option<Self> {
        Self::aux(word).or_else(|| {
            let (_, flags, other) = entry(word)?;
            (!other.is_empty() && flags & USUALLY_NOUN == 0).then_some(Self::Lexical(other))
        })
    }

    fn aux(word: &str) -> Option<Self> {
        match word {
            "am" | "is" | "are" | "isn't" | "aren't" => Some(Self::Be),
            "was" | "were" | "wasn't" | "weren't" => Some(Self::Was),
            "has" | "have" | "hasn't" | "haven't" => Some(Self::Have),
            "do" | "does" | "don't" | "doesn't" => Some(Self::Do),
            _ => None,
        }
    }

    fn form(self, word: &str, person: Person) -> &str {
        let third = person == Person::Third;
        let negative = word.ends_with("n't");
        match self {
            Self::Be => match (person, negative) {
                (Person::First, false) => "am",
                (Person::First, true) => "",
                (Person::Third, false) => "is",
                (Person::Third, true) => "isn't",
                (Person::Other, false) => "are",
                (Person::Other, true) => "aren't",
            },
            Self::Was => match (person == Person::Other, negative) {
                (true, false) => "were",
                (true, true) => "weren't",
                (false, false) => "was",
                (false, true) => "wasn't",
            },
            Self::Have => match (third, negative) {
                (true, false) => "has",
                (true, true) => "hasn't",
                (false, false) => "have",
                (false, true) => "haven't",
            },
            Self::Do => match (third, negative) {
                (true, false) => "does",
                (true, true) => "doesn't",
                (false, false) => "do",
                (false, true) => "don't",
            },
            Self::Lexical(other) => {
                if third == (tags(word) & THIRD_VERB != 0) {
                    word
                } else {
                    other
                }
            }
        }
    }
}

pub(crate) enum Decision {
    OutsideScope,
    Abstain,
    Accepted,
    Repair { span: Span, subject: Span, replacement: String },
}

pub(crate) fn observe(doc: &Document, p: &Paragraph, s: SentenceRef<'_>, at: usize, include_quoted: bool) -> Decision {
    let words = s.words;
    let word = words.at(at);
    let Some(verb) = Verb::at(word.lower) else { return Decision::OutsideScope };
    if at == 0 || !include_quoted && p.quoted_at(word.span.start) {
        return Decision::Abstain;
    }
    let previous = lower(words.at(at - 1));
    if previous == "to" || verb_requires_base(previous) {
        return Decision::Abstain;
    }
    let Some(start) = left_boundary(&doc.prose, words, at) else { return Decision::Abstain };
    let prefix = trim_adverbs(words.slice(start..at));
    if prefix.last().is_some_and(|word| lower(word) == "to" || verb_requires_base(lower(word))) {
        return Decision::Abstain;
    }
    let Some(subject) = subject(doc, prefix).or_else(|| existential(doc, words, start, at, verb)) else {
        return Decision::Abstain;
    };
    let Some(person) = subject.person else { return Decision::Abstain };
    let correction = verb.form(word.lower, person);
    if correction == word.lower.as_str() {
        return Decision::Accepted;
    }
    if correction.is_empty()
        || !include_quoted && p.quoted_at(subject.head.start)
        || matches!(verb, Verb::Was) && word.lower.starts_with("were") && irrealis(words.slice(..at))
        || matches!(verb, Verb::Lexical(_))
            && (tags(word.lower) & PAST != 0
                || !lexical_slot(doc, s, start, at, subject)
                || mandative(words.slice(..at))
                || past_context(words, at))
    {
        return Decision::Abstain;
    }
    let Some(replacement) = preserve_form(doc.text(word.span), word.lower, correction) else {
        return Decision::Abstain;
    };
    Decision::Repair { span: word.span, subject: subject.head, replacement }
}

fn entry(word: &str) -> Option<Lexeme> {
    let entries = if let Some(bucket) = bucket(word) {
        let (start, end) = INDEX[bucket];
        &LEXICON[start as usize..end as usize]
    } else {
        LEXICON
    };
    let index = entries.binary_search_by_key(&word, |entry| entry.0).ok()?;
    Some(entries[index])
}

fn tags(word: &str) -> u16 {
    entry(word).map_or(0, |entry| entry.1)
}

fn lower(word: WordRef<'_>) -> &str {
    word.lower.as_str()
}

fn left_boundary(prose: &str, words: Words<'_>, at: usize) -> Option<usize> {
    for i in (at.saturating_sub(WINDOW)..at).rev() {
        let gap = Span::new(words.at(i).span.end, words.at(i + 1).span.start);
        if gap.len() > MAX_GAP {
            return None;
        }
        if gap.slice(prose).chars().any(|c| !c.is_whitespace()) {
            return (i + 1 != at).then_some(i + 1);
        }
    }
    (at <= WINDOW).then_some(0)
}

fn trim_adverbs(words: Words<'_>) -> Words<'_> {
    let count = words
        .rev()
        .take(3)
        .take_while(|&w| matches!(lower(w), "not" | "never") || tags(lower(w)) & (ADVERB | 3) == ADVERB)
        .count();
    words.slice(..words.len() - count)
}

fn subject(doc: &Document, words: Words<'_>) -> Option<Subject> {
    let first = words.map(lower).position(|word| !matches!(word, "and" | "but" | "then" | "yet"))?;
    let words = words.slice(first..);
    let mut result = noun_phrase(doc, words, true);
    if let Some((marker, antecedent)) = words.split_last()
        && relativizer(lower(marker))
        && lower(marker) != "whom"
    {
        result = merge_subjects(result, relative_subject(doc, antecedent));
    }
    let mut coordination_start = 0;
    for (i, w) in words.enumerate().take(words.len().saturating_sub(1)) {
        let follower = words.at(i + 1);
        let explicit_subject = pronoun(lower(follower)).is_some()
            || determiner(lower(follower)) != 0
            || title_case(doc.text(follower.span));
        let marker = match lower(w) {
            "that" => explicit_subject && i != 0 && !preposition(lower(words.at(i - 1))),
            "because" | "although" | "if" | "when" | "while" | "unless" | "whether" => true,
            "and" | "but" => {
                let complete = has_finite_clause(doc, words.slice(coordination_start..i));
                if complete {
                    coordination_start = i + 1;
                }
                complete
            }
            _ => false,
        };
        if !marker {
            continue;
        }
        result = merge_subjects(result, noun_phrase(doc, words.slice(i + 1..), true));
    }
    result
}

fn merge_subjects(first: Option<Subject>, second: Option<Subject>) -> Option<Subject> {
    match (first, second) {
        (Some(a), Some(b)) if a.person != b.person => Some(Subject { person: None, ..a }),
        (Some(a), _) => Some(a),
        (None, b) => b,
    }
}

fn has_finite_clause(doc: &Document, words: Words<'_>) -> bool {
    words.enumerate().skip(1).any(|(i, w)| {
        let word = lower(w);
        (auxiliary(word) || tags(word) & FINITE != 0)
            && noun_phrase(doc, trim_adverbs(words.slice(..i)), true).is_some()
    })
}

fn relative_subject(doc: &Document, words: Words<'_>) -> Option<Subject> {
    let (last, preceding) = words.split_last()?;
    if matches!(lower(last), "i" | "he" | "she" | "it" | "you" | "we" | "they") {
        return None;
    }
    let mut result = None;
    for (i, anchor) in preceding.enumerate() {
        if determiner(lower(anchor)) != 0 {
            result = merge_subjects(result, noun_phrase(doc, words.slice(i..), false));
        }
    }
    let inner = nominal(doc, words.slice(preceding.len()..));
    if preceding.map(lower).any(preposition) { merge_subjects(result, inner) } else { result.or(inner) }
}

fn existential(doc: &Document, words: Words<'_>, start: usize, at: usize, verb: Verb) -> Option<Subject> {
    if !matches!(verb, Verb::Be | Verb::Was) || !matches!(lower(words.at(at - 1)), "there") {
        return None;
    }
    if start + 1 != at && !matches!(lower(words.at(at - 2)), "that" | "because" | "if" | "when" | "but" | "and" | "so")
    {
        return None;
    }
    let from = at + 1 + usize::from(words.get(at + 1).is_some_and(|w| lower(w) == "not"));
    existential_tail(doc, words, from)
}

fn existential_tail(doc: &Document, words: Words<'_>, from: usize) -> Option<Subject> {
    let limit = words.len().min(from + 6);
    let first = lower(words.get(from)?);
    if determiner(first) == 0 && pronoun(first).is_none() && tags(first) & (SINGULAR | PLURAL) == 0 {
        return None;
    }
    let mut result: Option<Subject> = None;
    for end in from + 1..=limit {
        let previous = words.at(end - 2).span.end;
        let current = words.at(end - 1).span.start;
        let gap = Span::new(previous, current);
        if gap.len() > MAX_GAP {
            return None;
        }
        let separator = gap.slice(&doc.prose).trim();
        if !separator.is_empty() {
            if !separator.starts_with([',', '.', ':', ';', '!', '?', '…']) {
                return None;
            }
            break;
        }
        if matches!(lower(words.at(end - 1)), "and" | "or") {
            return None;
        }
        let candidate = nominal(doc, words.slice(from..end));
        if let Some(alternative) = candidate {
            if let Some(earlier) = result
                && earlier.person != alternative.person
            {
                return None;
            }
            result = candidate;
        }
    }
    // A trailing adjective ("gay, exciting things", "other evils") means the head was never reached.
    result.filter(|subject| {
        determiner(first) != 0 || tags(&subject.head.slice(&doc.prose).to_lowercase()) & ADJECTIVE == 0
    })
}

fn noun_phrase(doc: &Document, words: Words<'_>, allow_relative: bool) -> Option<Subject> {
    if words.first().is_none_or(|first| preposition(lower(first)) || non_subject(lower(first))) {
        return None;
    }
    let split = words
        .enumerate()
        .skip(1)
        .find(|&(_, w)| preposition(lower(w)) || relativizer(lower(w)))
        .map_or(words.len(), |(i, _)| i);
    let subject = nominal(doc, words.slice(..split))?;
    let mut tail = words.slice(split..);
    while let Some((marker, rest)) = tail.split_first() {
        if relativizer(lower(marker)) {
            return (allow_relative && relative(doc, rest)).then_some(subject);
        }
        let end = rest.map(lower).position(|word| preposition(word) || relativizer(word)).unwrap_or(rest.len());
        nominal(doc, rest.slice(..end))?;
        tail = rest.slice(end..);
    }
    Some(subject)
}

fn nominal(doc: &Document, words: Words<'_>) -> Option<Subject> {
    let (first, tail) = words.split_first()?;
    if tail.is_empty()
        && let Some(person) = pronoun(lower(first)).or_else(|| demonstrative(lower(first)))
    {
        return Some(Subject { person: Some(person), head: first.span });
    }
    let det = determiner(lower(first));
    let core = if det == 0 { words } else { tail };
    let (head, modifiers) = core.split_last()?;
    let name = lower(head);
    let flags = tags(name);
    if pronoun(name).is_some()
        || determiner(name) != 0
        || auxiliary(name)
        || preposition(name)
        || non_subject(name)
        || modifiers.len() > 5
        || modifiers.map(lower).any(|word| {
            let flags = tags(word);
            determiner(word) != 0
                || pronoun(word).is_some()
                || auxiliary(word)
                || flags & (ADJECTIVE | SINGULAR | PLURAL) == 0
                || flags & FINITE != 0 && flags & (USUALLY_NOUN | ADJECTIVE) == 0
        })
    {
        return None;
    }
    if modifiers.is_empty()
        && det == 0
        && flags & (SINGULAR | PLURAL) == 0
        && flags & PROPER != 0
        && title_case(doc.text(head.span))
    {
        let person = (!name.ends_with('s')).then_some(Person::Third);
        return Some(Subject { person, head: head.span });
    }
    if det == 0 && flags & (SINGULAR | PLURAL) == 0 {
        return None;
    }
    if det == 0 && flags & FINITE != 0 && flags & USUALLY_NOUN == 0 {
        return None;
    }
    if flags & (SINGULAR | PLURAL) == 0 && (flags & (FINITE | PARTICIPLE) != 0 || det == 3 && flags != 0) {
        return None;
    }
    let numbers = flags & (SINGULAR | PLURAL);
    let numbers = if numbers == 0 {
        det
    } else if det == 0 {
        numbers
    } else {
        numbers & det
    };
    let person = if collective(name) || det != 0 && numbers & det == 0 || title_case(doc.text(head.span)) && det != 0 {
        None
    } else {
        match numbers {
            SINGULAR => Some(Person::Third),
            PLURAL => Some(Person::Other),
            _ => None,
        }
    };
    Some(Subject { person, head: head.span })
}

fn relative(doc: &Document, words: Words<'_>) -> bool {
    for (i, w) in words.enumerate() {
        let word = lower(w);
        if tags(word) & FINITE == 0 && Verb::at(word).is_none() && !auxiliary(word) {
            continue;
        }
        let prefix = trim_adverbs(words.slice(..i));
        if !prefix.is_empty() && noun_phrase(doc, prefix, false).is_none() {
            continue;
        }
        let mut rest = words.slice(i + 1..);
        if auxiliary(word) {
            let skip = rest
                .take(4)
                .take_while(|&w| {
                    let next = lower(w);
                    auxiliary(next)
                        || tags(next) & (PARTICIPLE | ADVERB) != 0
                        || verb_requires_base(word) && Verb::at(next).is_some() && tags(next) & THIRD_VERB == 0
                })
                .count();
            if rest.is_empty() || verb_requires_base(word) && skip == 0 {
                continue;
            }
            rest = rest.slice(skip..);
        }
        let rest = trim_adverbs(rest);
        if rest.is_empty()
            || noun_phrase(doc, rest, false).is_some()
            || preposition(lower(rest.at(0))) && noun_phrase(doc, rest.slice(1..), false).is_some()
        {
            return true;
        }
    }
    false
}

fn lexical_slot(doc: &Document, sentence: SentenceRef<'_>, start: usize, at: usize, subject: Subject) -> bool {
    let words = sentence.words;
    let word = lower(words.at(at));
    let prev = words.at(at - 1);
    let noun = tags(word) & (SINGULAR | PLURAL) != 0;
    if noun && (preposition(lower(prev)) || competing_nominal(doc, words, start, at)) {
        return false;
    }
    if prev.span == subject.head && preposition(word) && pronoun(lower(prev)).is_none() && determiner(lower(prev)) == 0
    {
        return false;
    }
    let Some(next) = words.get(at + 1) else {
        if noun && prev.span == subject.head && pronoun(lower(prev)).is_none() {
            return false;
        }
        return doc.prose[words.at(at).span.end..sentence.span.end]
            .chars()
            .next()
            .is_some_and(|c| matches!(c, '.' | '!' | '?' | '”' | '’' | '"'));
    };
    let gap = Span::new(words.at(at).span.end, next.span.start);
    if gap.len() > MAX_GAP {
        return false;
    }
    if gap.slice(&doc.prose).chars().any(|c| !c.is_whitespace()) {
        if noun && prev.span == subject.head && pronoun(lower(prev)).is_none() {
            return false;
        }
        return gap.slice(&doc.prose).starts_with(['.', ',', ';', '!', '?']);
    }
    let word = lower(next);
    if noun && title_case(doc.text(words.at(at).span)) {
        return false;
    }
    pronoun(word).is_some()
        || determiner(word) != 0
        || preposition(word)
        || tags(word) & FINITE == 0 && (!noun || tags(word) & (ADJECTIVE | ADVERB | PROPER) != 0)
}

fn competing_nominal(doc: &Document, words: Words<'_>, start: usize, at: usize) -> bool {
    for i in at + 1..words.len().min(at + 12) {
        let gap = Span::new(words.at(i - 1).span.end, words.at(i).span.start);
        if gap.len() > MAX_GAP || gap.slice(&doc.prose).chars().any(|c| !c.is_whitespace()) {
            break;
        }
        let next = lower(words.at(i));
        let finite = auxiliary(next) || tags(next) & FINITE != 0 && tags(next) & (SINGULAR | PLURAL) == 0;
        let relative =
            i == at + 1 && pronoun(next).is_some() && words.get(i + 1).is_some_and(|verb| auxiliary(lower(verb)));
        if (finite || relative)
            && noun_phrase(doc, words.slice(start..i), false)
                .is_some_and(|reading| reading.head.start >= words.at(at).span.start)
        {
            return true;
        }
    }
    false
}

pub(crate) fn auxiliary(word: &str) -> bool {
    matches!(
        word,
        "is" | "are"
            | "was"
            | "were"
            | "had"
            | "has"
            | "have"
            | "did"
            | "do"
            | "does"
            | "will"
            | "would"
            | "shall"
            | "should"
            | "can"
            | "could"
            | "may"
            | "might"
            | "must"
            | "been"
            | "be"
    ) || word.ends_with("n't")
}

fn verb_requires_base(word: &str) -> bool {
    let base = word.strip_suffix("n't").unwrap_or(word);
    matches!(
        base,
        "do" | "does"
            | "did"
            | "will"
            | "would"
            | "shall"
            | "should"
            | "can"
            | "could"
            | "may"
            | "might"
            | "must"
            | "wo"
            | "ca"
    )
}

fn preposition(word: &str) -> bool {
    matches!(
        word,
        "of" | "in"
            | "on"
            | "for"
            | "with"
            | "by"
            | "from"
            | "to"
            | "near"
            | "at"
            | "under"
            | "over"
            | "beside"
            | "behind"
            | "around"
            | "between"
            | "without"
            | "within"
            | "about"
            | "like"
    )
}

fn relativizer(word: &str) -> bool {
    matches!(word, "who" | "whom" | "which" | "that")
}

fn pronoun(word: &str) -> Option<Person> {
    match word {
        "i" => Some(Person::First),
        "he" | "she" | "it" | "someone" | "anyone" | "everyone" | "nobody" | "somebody" | "anything" | "something"
        | "everything" | "nothing" | "everybody" | "anybody" => Some(Person::Third),
        "we" | "you" | "they" => Some(Person::Other),
        _ => None,
    }
}

fn demonstrative(word: &str) -> Option<Person> {
    match word {
        "this" | "that" | "each" | "either" | "neither" => Some(Person::Third),
        "these" | "those" => Some(Person::Other),
        _ => None,
    }
}

fn non_subject(word: &str) -> bool {
    matches!(
        word,
        "who"
            | "whom"
            | "whose"
            | "what"
            | "which"
            | "how"
            | "where"
            | "why"
            | "when"
            | "there"
            | "if"
            | "unless"
            | "whether"
            | "although"
            | "because"
            | "while"
            | "and"
            | "or"
            | "but"
    )
}

fn determiner(word: &str) -> u16 {
    match word {
        "a" | "an" | "this" | "that" | "each" | "every" | "another" => SINGULAR,
        "these" | "those" | "many" | "several" | "both" | "few" | "fewer" => PLURAL,
        "the" | "some" | "any" | "no" | "all" | "most" | "your" | "my" | "his" | "her" | "its" | "our" | "their" => 3,
        _ if word.ends_with("'s") => 3,
        _ => 0,
    }
}

fn collective(word: &str) -> bool {
    matches!(
        word,
        "audience"
            | "class"
            | "committee"
            | "company"
            | "couple"
            | "data"
            | "crew"
            | "crowd"
            | "family"
            | "government"
            | "group"
            | "herd"
            | "jury"
            | "lot"
            | "majority"
            | "minority"
            | "number"
            | "pair"
            | "part"
            | "party"
            | "percent"
            | "police"
            | "portion"
            | "rest"
            | "series"
            | "staff"
            | "team"
            | "variety"
            | "none"
            | "half"
            | "plenty"
            | "news"
            // The same word for one and for several.
            | "aircraft"
            | "deer"
            | "fish"
            | "offspring"
            | "sheep"
            | "spacecraft"
            | "species"
            // Plurals the word list has only as singulars.
            | "handcuffs"
            | "seas"
            | "tabs"
    )
}

fn irrealis(words: Words<'_>) -> bool {
    words.rev().take(WINDOW).any(|w| matches!(lower(w), "if" | "wish" | "wishes" | "wished" | "though" | "suppose"))
}

fn mandative(words: Words<'_>) -> bool {
    words.rev().take(WINDOW).any(|w| {
        matches!(
            lower(w),
            "demand"
                | "demands"
                | "demanded"
                | "insist"
                | "insists"
                | "insisted"
                | "insisting"
                | "insistence"
                | "proposal"
                | "propose"
                | "proposes"
                | "proposed"
                | "recommend"
                | "recommends"
                | "recommended"
                | "recommendation"
                | "request"
                | "requests"
                | "requested"
                | "require"
                | "requires"
                | "required"
                | "requirement"
                | "suggest"
                | "suggests"
                | "suggested"
                | "suggesting"
                | "suggestion"
                | "essential"
                | "important"
                | "necessary"
        )
    })
}

fn past_context(words: Words<'_>, at: usize) -> bool {
    let context = words.slice(at.saturating_sub(WINDOW)..at);
    if context.map(lower).any(|word| matches!(word, "now" | "today" | "currently")) {
        return false;
    }
    context
        .filter(|&w| {
            let word = lower(w);
            tags(word) & (PAST | 3) == PAST && (Verb::at(word).is_none() || matches!(word, "was" | "were"))
        })
        .nth(1)
        .is_some()
}

fn title_case(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_uppercase)
}

fn preserve_form(raw: &str, folded: &str, correction: &str) -> Option<String> {
    let apostrophe = raw.chars().find(|c| matches!(c, '’' | '‘' | 'ʼ'));
    let mut result =
        if let Some(mark) = apostrophe { correction.replace('\'', &mark.to_string()) } else { correction.to_owned() };
    if raw.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase) {
        result.make_ascii_uppercase();
    } else if title_case(raw) && raw.chars().skip(1).filter(|c| c.is_alphabetic()).all(char::is_lowercase) {
        result.get_mut(..1)?.make_ascii_uppercase();
    } else if raw != folded && !raw.chars().filter(|c| c.is_alphabetic()).all(char::is_lowercase) {
        return None;
    }
    Some(result)
}
