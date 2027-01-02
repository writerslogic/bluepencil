use super::{
    ADJECTIVE, ADVERB, Decision, FINITE, MAX_GAP, PARTICIPLE, PAST, PLURAL, PROPER, Person, SINGULAR, THIRD_VERB,
    USUALLY_NOUN, Verb, auxiliary, collective, competing_nominal, determiner, entry, existential, existential_tail,
    left_boundary, lexical_slot, lower, mandative, nominal, noun_phrase, past_context, preposition, preserve_form,
    pronoun, relativizer, tags, verb_requires_base,
};
use crate::analysis::pos::Tags;
use crate::{Document, Paragraph, SentenceRef, Span, WordRef, Words};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use super::model;

mod contextual;

const DEFAULT_SUPPORT: i16 = 5;
const EDIT_COST: i16 = 3;
const MAX_READINGS: usize = 16;

/// Agreement decision policy for a retained analysis session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
#[serde(rename_all = "kebab-case")]
pub enum AgreementStrategy {
    /// The original agreement rules.
    Incumbent,
    /// Rank constrained readings using grammatical evidence.
    #[default]
    Lattice,
    /// Score possible readings with the model only when it can change the action.
    Selective,
    /// Score every admitted site with the model.
    Learned,
    /// Compare possible edits and keeping the text using a contextual repair model.
    Contextual,
    /// Run contextual inference at every admitted site, including sites without a possible repair.
    ContextualAlways,
    /// Compare the expanded interpretations using the unlearned scores.
    ContextualStructure,
}

/// Person of a proposed subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgreementPerson {
    First,
    Second,
    Third,
}

/// Number of a proposed subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgreementNumber {
    Singular,
    Plural,
    /// The same agreement form is used for both numbers.
    Either,
}

/// Syntactic relation between the target and its possible subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgreementRelation {
    Subject,
    Relative,
    Coordinated,
    Interrupted,
    Inverted,
    Existential,
}

/// Subject reading licensing a finite verb form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AgreementController {
    /// Subject head in UTF-8 bytes. For coordination this is the first conjunct's head.
    pub span: Span,
    /// Person associated with the reading.
    pub person: AgreementPerson,
    /// Number associated with the reading.
    pub number: AgreementNumber,
    /// How the subject governs the target.
    pub relation: AgreementRelation,
}

impl AgreementController {
    fn form_class(self) -> Person {
        match (self.person, self.number) {
            (AgreementPerson::First, AgreementNumber::Singular) => Person::First,
            (AgreementPerson::Third, AgreementNumber::Singular) => Person::Third,
            _ => Person::Other,
        }
    }

    pub(crate) fn description(self) -> &'static str {
        use AgreementNumber::{Either, Plural, Singular};
        use AgreementPerson::{First, Second, Third};
        match (self.person, self.number) {
            (First, Singular) => "first-person singular",
            (First, Plural) => "first-person plural",
            (Second, _) => "second-person",
            (Third, Singular) => "third-person singular",
            (Third, Plural) => "third-person plural",
            (_, Either) => "number-neutral",
        }
    }
}

/// Grammatical role proposed for the word under examination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgreementRole {
    Finite,
    Noun,
    Imperative,
    Infinitive,
    BareComplement,
    Participle,
    Modifier,
    Past,
    Irrealis,
    ProtectedQuotation,
    Unresolved,
}

/// One path through the interpretation lattice and its action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgreementReading {
    /// Role assigned to the target.
    pub role: AgreementRole,
    /// Subject of the verb when established by this reading.
    pub subject: Option<AgreementController>,
    /// Single-token replacement. Null means leave the source unchanged.
    pub replacement: Option<String>,
    /// Relative support after the edit cost and any learned adjustment.
    pub score: i16,
}

/// Result of comparing the best repair against competing actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgreementOutcome {
    Repair,
    Keep,
    Abstain,
}

/// A revision-tagged interpretation of a selected agreement target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgreementExplanation {
    /// Document revision to which all spans refer.
    pub revision: u64,
    /// Target word in original UTF-8 bytes.
    pub span: Span,
    /// Whether the target is inside a quotation or dialogue.
    pub quoted: bool,
    /// Whether the learned role scorer ran for this target.
    pub model_used: bool,
    /// Winning action after applying the configured minimum margin.
    pub outcome: AgreementOutcome,
    /// Best repair score minus the best distinct competing action, if any repair is licensed.
    pub margin: Option<i16>,
    /// Candidate readings, in decreasing score order.
    pub readings: Vec<AgreementReading>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Path<'a> {
    role: AgreementRole,
    subject: Option<AgreementController>,
    replacement: Option<&'a str>,
    support: i16,
}

impl Path<'_> {
    fn score(self, adjustment: i16) -> i16 {
        self.support - if self.replacement.is_some() { EDIT_COST } else { 0 }
            + match self.role {
                AgreementRole::Finite => adjustment,
                AgreementRole::Noun => -adjustment,
                _ => 0,
            }
    }
}

const UNRESOLVED: Path<'static> =
    Path { role: AgreementRole::Unresolved, subject: None, replacement: None, support: DEFAULT_SUPPORT };

struct Lattice<'a> {
    paths: [Path<'a>; MAX_READINGS],
    len: usize,
    saturated: bool,
}

impl<'a> Lattice<'a> {
    fn new() -> Self {
        Self { paths: [UNRESOLVED; MAX_READINGS], len: 1, saturated: false }
    }

    fn push(&mut self, path: Path<'a>) {
        if let Some(existing) = self.paths[..self.len]
            .iter_mut()
            .find(|p| (p.role, p.subject, p.replacement) == (path.role, path.subject, path.replacement))
        {
            existing.support = existing.support.max(path.support);
        } else if let Some(slot) = self.paths.get_mut(self.len) {
            *slot = path;
            self.len += 1;
        } else {
            self.saturated = true;
        }
    }

    fn keep(&mut self, role: AgreementRole, support: i16) {
        self.push(Path { role, subject: None, replacement: None, support });
    }

    fn paths(&self) -> &[Path<'a>] {
        &self.paths[..self.len]
    }
}

enum Scores {
    Grammar(i16),
    Contextual([i16; MAX_READINGS]),
}

impl Scores {
    fn at(&self, index: usize, path: Path<'_>) -> i16 {
        match self {
            Self::Grammar(adjustment) => path.score(*adjustment),
            Self::Contextual(scores) => scores[index],
        }
    }
}

#[derive(Clone, Copy)]
struct Ranking<'a> {
    keep: Path<'a>,
    keep_score: i16,
    repair: Option<Path<'a>>,
    margin: Option<i16>,
}

impl<'a> Ranking<'a> {
    fn permits(self, min_margin: u8) -> bool {
        self.margin.is_some_and(|m| m > 0 && m >= i16::from(min_margin))
    }

    fn outcome(self, min_margin: u8) -> AgreementOutcome {
        if self.permits(min_margin) {
            AgreementOutcome::Repair
        } else if self.keep.role != AgreementRole::Unresolved && self.margin.is_none_or(|m| m <= 0) {
            AgreementOutcome::Keep
        } else {
            AgreementOutcome::Abstain
        }
    }
}

struct Site<'a> {
    verb: Verb,
    flags: u16,
    target: WordRef<'a>,
    sentence: SentenceRef<'a>,
    at: usize,
    quoted: bool,
}

impl<'a> Site<'a> {
    fn new(p: &Paragraph, sentence: SentenceRef<'a>, at: usize) -> Option<Self> {
        let target = sentence.words.at(at);
        let (verb, flags) = match Verb::aux(lower(target)) {
            Some(verb) => (verb, 0),
            None => {
                let (_, flags, alternate) = entry(lower(target))?;
                if alternate.is_empty() {
                    return None;
                }
                (Verb::Lexical(alternate), flags)
            }
        };
        Some(Self { verb, flags, target, sentence, at, quoted: p.quoted_at(target.span.start) })
    }

    fn lattice(&self, doc: &Document, p: &Paragraph, in_quotes: bool) -> Lattice<'a> {
        use AgreementRole as Role;

        let mut lattice = Lattice::new();
        if self.quoted && !in_quotes {
            lattice.keep(Role::ProtectedQuotation, 28);
            return lattice;
        }

        let at = self.at;
        let words = self.sentence.words;
        let start = if at == 0 { Some(0) } else { left_boundary(&doc.prose, words, at) };
        let prefix = trim_adverbs(words.slice(start.unwrap_or(at)..at));
        if let Some(last) = prefix.last() {
            if lower(last) == "to" {
                lattice.keep(Role::Infinitive, 26);
                return lattice;
            }
            if verb_requires_base(lower(last))
                || contracted_modal(lower(last))
                || object_complement(prefix)
                || self.flags & THIRD_VERB == 0 && matches!(self.verb, Verb::Lexical(_)) && perceived(prefix)
            {
                lattice.keep(Role::BareComplement, 26);
                return lattice;
            }
        }
        if self.flags & PARTICIPLE != 0
            && prefix.last().is_some_and(|w| auxiliary(lower(w)) || matches!(lower(w), "having" | "being"))
        {
            lattice.keep(Role::Participle, 24);
        }
        if self.flags & PAST != 0
            || matches!(lower(self.target), "broadcast" | "quit")
            || self.flags & THIRD_VERB == 0 && matches!(self.verb, Verb::Lexical(_)) && past_context(words, at)
        {
            lattice.keep(Role::Past, 22);
        }

        let nominal_target = self.flags & (SINGULAR | PLURAL) != 0;
        if matches!(self.verb, Verb::Lexical(_)) && at != 0 && self.not_a_verb(doc) {
            lattice.keep(Role::Unresolved, 24);
        }
        if at != 0 && (self.noun_in_phrase(doc, words) || self.literary_form(doc, words)) {
            lattice.keep(Role::Unresolved, 26);
        }
        if let Some(start) = start {
            if matches!(self.verb, Verb::Lexical(_)) && elided_modal(words.slice(start..at)) {
                lattice.keep(Role::BareComplement, 22);
            }
            if start != 0 && boundary_hides_subject(doc, words, start) {
                lattice.keep(Role::Unresolved, 22);
            }
            let earlier = |word: &str| prefix.map(lower).any(|w| w == word);
            // "The contrast between this and that is"; "every stride and every turn was".
            if earlier("and") && (earlier("between") || earlier("every") || earlier("each")) {
                lattice.keep(Role::Unresolved, 22);
            }
            // "The son of a king and a queen is": one son, or a son and a queen.
            let singular = self.flags & THIRD_VERB != 0 || matches!(lower(self.target), "is" | "was" | "has" | "does");
            if singular && one_of_a_pair(prefix) {
                lattice.keep(Role::Unresolved, 22);
            }
            if coordinated_names(doc, prefix) {
                lattice.keep(Role::Unresolved, 22);
            }
            let question = inverted(doc, self.sentence, start, at, self.verb);
            if nominal_target && competing_nominal(doc, words, start, at) {
                lattice.keep(Role::Noun, 26);
            }
            if at == start && question.is_none() && matches!(self.verb, Verb::Do | Verb::Have | Verb::Lexical(_)) {
                lattice.keep(Role::Imperative, 13);
            } else if nominal_target && imperative_object(doc, words, start, at) {
                lattice.keep(Role::Imperative, 21);
            }
            if start != 0 && prefix.first().is_some_and(|w| pronoun(lower(w)).is_none()) {
                let before = gap(doc, words.at(start - 1), words.at(start));
                if before.is_some_and(|separator| {
                    separator.contains(['“', '”', '‘', '’', '"', '\'', '(', ')', '[', ']', '/', '&'])
                        || separator.bytes().any(|c| c.is_ascii_digit())
                }) {
                    lattice.keep(Role::Unresolved, 19);
                }
                if before == Some(",") && prefix.first().is_some_and(|w| lower(w) == "and") {
                    lattice.keep(Role::Unresolved, 19);
                }
            }
            if matches!(self.verb, Verb::Was) && lower(self.target).starts_with("were") && hypothetical(prefix) {
                lattice.keep(Role::Irrealis, 23);
            }
            if matches!(self.verb, Verb::Lexical(_)) && mandative(prefix) {
                lattice.keep(Role::BareComplement, 22);
            }
            for_subjects(doc, prefix, |head, relation| {
                self.add_subject(doc, p, start, head, relation, &mut lattice);
            });
            if nominal_target
                && prefix.last().is_some_and(|w| preposition(lower(w)) || determiner(lower(w)) != 0)
                && !(prefix.last().is_some_and(|w| lower(w) == "that")
                    && lattice.paths().iter().any(|path| {
                        path.subject.is_some_and(|controller| controller.relation == AgreementRelation::Relative)
                    }))
            {
                lattice.keep(Role::Noun, 20);
            }
            if let Some(head) = existential_reading(doc, self.sentence, start, at, self.verb) {
                self.add_subject(doc, p, start, head, AgreementRelation::Existential, &mut lattice);
            }
            if let Some(head) = question {
                self.add_subject(doc, p, start, head, AgreementRelation::Inverted, &mut lattice);
            }
        } else if let Some(head) = interrupted(doc, words, at) {
            self.add_subject(doc, p, at, head, AgreementRelation::Interrupted, &mut lattice);
        }
        lattice
    }

    fn add_subject(
        &self,
        doc: &Document,
        p: &Paragraph,
        start: usize,
        head: super::Subject,
        relation: AgreementRelation,
        lattice: &mut Lattice<'a>,
    ) {
        if p.quoted_at(head.head.start) != self.quoted {
            return;
        }
        let words = self.sentence.words;
        let index = words.partition_point(|w| w.span.start < head.head.start);
        let Some(word) = words.get(index) else { return };
        let nominal = pronoun(lower(word)).is_none();
        if self.not_the_subject(doc, start, index, relation) {
            return;
        }
        if relation == AgreementRelation::Relative && nominal && self.other_antecedent(start, index) {
            lattice.keep(AgreementRole::Unresolved, 20);
        }
        let mut support = match relation {
            AgreementRelation::Existential => 15,
            AgreementRelation::Relative => 16,
            AgreementRelation::Coordinated => 18,
            AgreementRelation::Subject | AgreementRelation::Interrupted | AgreementRelation::Inverted => 17,
        };
        if matches!(self.verb, Verb::Lexical(_)) {
            let ordinary = self.flags & USUALLY_NOUN == 0 && lexical_slot(doc, self.sentence, start, self.at, head);
            if ordinary {
                support -= 2;
            } else if relation == AgreementRelation::Subject && loose_lexical_slot(doc, words, start, self.at, head) {
                support = 12;
                lattice.keep(AgreementRole::Noun, 9);
            } else {
                return;
            }
            if nominal && tags(lower(word)) == 0 {
                lattice.keep(AgreementRole::Unresolved, 20);
            }
            if self.completes_phrase(doc, words, index)
                || nominal && relation == AgreementRelation::Subject && self.ends_compound(doc, words, start)
            {
                lattice.keep(AgreementRole::Noun, 22);
            }
            if nominal && self.flags & (SINGULAR | PLURAL | ADJECTIVE | ADVERB) != 0 {
                let noun = self.flags & (SINGULAR | PLURAL) != 0;
                let modifier = self.flags & (ADJECTIVE | ADVERB) != 0;
                let object = unambiguous_object(doc, words, self.at);
                if noun
                    && relation != AgreementRelation::Relative
                    && !object
                    && (nominal_continuation(doc, words, self.at) || noun_compound(doc, words, self.at))
                {
                    lattice.keep(AgreementRole::Noun, 23);
                } else if modifier && !object && relation != AgreementRelation::Relative {
                    lattice.keep(AgreementRole::Modifier, 20);
                } else if super::title_case(doc.text(self.target.span))
                    || preposition(lower(self.target))
                    || pronoun(lower(words.at(start))).is_none() && preposition(lower(words.at(self.at - 1)))
                {
                    lattice.keep(AgreementRole::Unresolved, 19);
                }
            }
        } else if relation == AgreementRelation::Subject
            && index + 1 < self.at
            && words.get(self.at + 1).is_some_and(|next| Verb::aux(lower(next)).is_some())
        {
            lattice.keep(AgreementRole::Unresolved, 19);
        }
        if nominal && (proper_phrase(doc, words, index) || multiple_quantity_readings(doc, self.sentence, index)) {
            lattice.keep(AgreementRole::Unresolved, 19);
        }

        let (person, number) = match (lower(word), relation, head.person) {
            (_, AgreementRelation::Coordinated, _) => (AgreementPerson::Third, AgreementNumber::Plural),
            ("i", _, _) => (AgreementPerson::First, AgreementNumber::Singular),
            ("we", _, _) => (AgreementPerson::First, AgreementNumber::Plural),
            ("you", _, _) => (AgreementPerson::Second, AgreementNumber::Either),
            ("they", _, _) => (AgreementPerson::Third, AgreementNumber::Either),
            (_, _, Some(Person::Third)) => (AgreementPerson::Third, AgreementNumber::Singular),
            (_, _, Some(Person::Other)) => (AgreementPerson::Third, AgreementNumber::Plural),
            (_, _, Some(Person::First)) => (AgreementPerson::First, AgreementNumber::Singular),
            (_, _, None) => {
                if collective(lower(word)) || tags(lower(word)) & (SINGULAR | PLURAL) == SINGULAR | PLURAL {
                    self.add_finite(
                        lattice,
                        word.span,
                        relation,
                        AgreementPerson::Third,
                        AgreementNumber::Singular,
                        support,
                    );
                    self.add_finite(
                        lattice,
                        word.span,
                        relation,
                        AgreementPerson::Third,
                        AgreementNumber::Plural,
                        support,
                    );
                } else {
                    lattice.keep(AgreementRole::Unresolved, support);
                }
                return;
            }
        };
        self.add_finite(lattice, word.span, relation, person, number, support);
    }

    /// A word before the verb that cannot be its subject.
    fn not_the_subject(&self, doc: &Document, start: usize, index: usize, relation: AgreementRelation) -> bool {
        let words = self.sentence.words;
        let word = lower(words.at(index));
        let before = index.checked_sub(1).filter(|at| *at >= start).map(|at| lower(words.at(at)));
        let lexical = matches!(self.verb, Verb::Lexical(_));
        let direct = relation == AgreementRelation::Subject;
        let joined = self.at.checked_sub(1).map_or("", |at| lower(words.at(at)));
        // "I like computer games"
        let between = words.slice((index + 1).min(self.at)..self.at);
        if direct
            && lexical
            && pronoun(word).is_some()
            && !between.map(lower).any(|w| matches!(w, "and" | "but" | "or" | "then"))
            && between.map(lower).any(|w| tags(w) & super::FINITE != 0)
        {
            return true;
        }
        // "Inside there were insects"
        if direct && joined == "there" && index + 1 != self.at {
            return true;
        }
        // "Even shaking hands is impossible"
        if direct
            && index + 1 == self.at
            && matches!(lower(self.target), "is" | "was" | "has" | "does")
            && before.is_some_and(|word| word.ends_with("ing") && tags(word) & PARTICIPLE != 0)
        {
            return true;
        }
        // "So vivid it felt like they weren't"; "his eyes saw everything clearly yet were hazy".
        if direct && index + 1 != self.at && matches!(joined, "i" | "he" | "she" | "we" | "they")
            || relation == AgreementRelation::Relative && matches!(joined, "and" | "but" | "or" | "yet")
        {
            return true;
        }
        // "Cutting open my face"
        if lexical && index + 1 == self.at && word.ends_with("ing") && self.flags & ADJECTIVE != 0 {
            return true;
        }
        // "How much money do we need"
        if direct
            && !lexical
            && !matches!(word, "i" | "we" | "you" | "they" | "he" | "she")
            && words.get(self.at + 1).is_some_and(|next| {
                matches!(lower(next), "i" | "we" | "you" | "they" | "he" | "she")
                    && gap(doc, self.target, next) == Some("")
            })
        {
            return true;
        }
        if matches!(word, "it" | "this" | "that") {
            // "That in those regions elephants are numerous"
            if direct && word == "that" && index + 1 != self.at {
                return true;
            }
            // "Holding it open", "flung back that offer".
            return lexical
                && before.is_some_and(|governor| {
                    let particle = matches!(governor, "up" | "down" | "back" | "out" | "off" | "away" | "over");
                    let verb = governor.ends_with("ing")
                        || tags(governor) & (FINITE | THIRD_VERB | PARTICIPLE | PAST) != 0
                            && tags(governor) & (SINGULAR | PLURAL) == 0;
                    // "Cut it close"
                    let state = self.flags & ADJECTIVE != 0 && tags(governor) & (FINITE | PAST) != 0;
                    particle || (verb || state) && !embedding_verb(governor) && !auxiliary(governor)
                });
        }
        if pronoun(word).is_some() {
            return false;
        }
        // "There was no young Mrs. Martin"
        if tags(word) & ADJECTIVE != 0
            && words.get(index + 1).is_some_and(|next| {
                index + 1 != self.at
                    && super::title_case(doc.text(next.span))
                    && gap(doc, words.at(index), next) == Some("")
            })
        {
            return true;
        }
        let adverb =
            matches!(word, "up" | "down" | "back" | "out" | "off" | "away" | "over" | "today" | "tonight" | "well");
        if adverb && before.is_none_or(|word| determiner(word) == 0) {
            return true;
        }
        if !direct {
            return false;
        }
        // "Bad work like this"
        let flags = tags(word);
        lexical
            && index + 1 == self.at
            && flags & ADJECTIVE != 0
            && flags & (PLURAL | PROPER) == 0
            && words.slice(start..index).all(|w| determiner(lower(w)) == 0)
    }

    /// "One of the others who was nearest"; "the softening influence of the arts which makes".
    fn other_antecedent(&self, start: usize, index: usize) -> bool {
        let who = self.at.checked_sub(1).is_some_and(|at| lower(self.sentence.words.at(at)) == "who");
        // "All the events that happened in my life that were too good to be true"
        let plural = self.verb.form(lower(self.target), Person::Other) == lower(self.target);
        let earlier = self
            .sentence
            .words
            .slice(..index)
            .windows(2)
            .rev()
            .take(8)
            .any(|pair| plural && relativizer(lower(pair.at(1))) && tags(lower(pair.at(0))) & PLURAL != 0);
        if earlier {
            return true;
        }
        let words = self.sentence.words.slice(start..index);
        words.windows(2).rev().take(5).any(|pair| {
            let noun = lower(pair.at(0));
            if who && noun != "one" || lower(pair.at(1)) == "to" {
                return false;
            }
            let agrees = |person| self.verb.form(lower(self.target), person) == lower(self.target);
            preposition(lower(pair.at(1)))
                && (tags(noun) & (SINGULAR | PROPER) != 0 && tags(noun) & PLURAL == 0 && agrees(Person::Third)
                    || tags(noun) & PLURAL != 0 && agrees(Person::Other))
        })
    }

    /// Words whose other roles the lexicon misses, and capitalized titles ("Miss Austen").
    fn not_a_verb(&self, doc: &Document) -> bool {
        let words = self.sentence.words;
        let target = lower(self.target);
        let modifier = tags(target) & (ADJECTIVE | ADVERB) != 0;
        let next = words.get(self.at + 1).filter(|&next| gap(doc, self.target, next) == Some(""));
        let follows = |word: &str| next.is_some_and(|next| lower(next) == word);
        // "Very weary", "as pale as", "this pale crescent".
        let described = match lower(words.at(self.at - 1)) {
            "very" | "too" => true,
            "so" | "how" => modifier,
            "as" => modifier || follows("as"),
            // "Everybody present, except the prisoner"
            "something" | "anything" | "nothing" | "everything" | "everybody" | "everyone" | "nobody" | "anybody" => {
                next.is_none() && (modifier || self.flags & (FINITE | THIRD_VERB) == 0)
            }
            "this" | "that" => {
                self.flags & (FINITE | THIRD_VERB) == 0
                    && next.is_some_and(|next| tags(lower(next)) & (SINGULAR | PLURAL | ADJECTIVE) != 0)
            }
            _ => false,
        };
        described
            || target == "long" && follows("ago")
            || matches!(target, "till" | "further" | "absent" | "wet" | "pale")
            || super::title_case(doc.text(self.target.span))
                && !doc.text(self.target.span).chars().all(char::is_uppercase)
    }

    /// A noun that shares its spelling with a verb, after the article, possessive or quantity its
    /// phrase began with: "cast a glance", "a brief standing sleep", "taking little notice".
    fn noun_in_phrase(&self, doc: &Document, words: Words<'_>) -> bool {
        if !matches!(self.verb, Verb::Lexical(_)) {
            return false;
        }
        let known_noun = self.flags & (SINGULAR | PLURAL) != 0;
        for (distance, word) in words.slice(..self.at).rev().take(4).enumerate() {
            let raw = lower(word);
            let next = words.at(self.at - distance);
            // Stacked adjectives may be set off by commas: "a low, long laugh".
            if gap(doc, word, next)
                .is_none_or(|gap| !gap.chars().all(|c| c.is_whitespace() || c == '_' || c == ',' && distance > 0))
            {
                return false;
            }
            if distance > 0 && matches!(raw, "this" | "that" | "these" | "those" | "some" | "another" | "one") {
                return true;
            }
            if matches!(
                raw,
                "a" | "an" | "the" | "my" | "his" | "her" | "its" | "our" | "your" | "their" | "little" | "such"
            ) {
                return true;
            }
            let modifier = tags(raw) & (ADJECTIVE | PARTICIPLE) != 0
                || raw.ends_with("ing")
                    && words.slice(..self.at - 1 - distance).last().is_some_and(|w| matches!(lower(w), "a" | "an"))
                || raw.contains('-')
                || raw == "one"
                || tags(raw) == 0
                    && ["ing", "less", "ful", "ous", "ish", "ive", "ly", "able"].iter().any(|end| raw.ends_with(end));
            // An unlisted word is taken for an adjective only beside the target.
            if !modifier && !(known_noun && distance == 0 && tags(raw) == 0 && super::pronoun(raw).is_none()) {
                return false;
            }
        }
        false
    }

    /// Older and literary forms that agree by rules of their own.
    fn literary_form(&self, doc: &Document, words: Words<'_>) -> bool {
        let target = lower(self.target);
        let before = words.slice(..self.at);
        let back = |distance: usize| before.len().checked_sub(distance).map_or("", |at| lower(before.at(at)));
        let previous = back(1);
        let initial = doc.text(before.at(before.len() - 1).span);
        if matches!(previous, "ye" | "thou" | "thee")
            || initial.len() == 1 && initial != "I" && super::title_case(initial)
        {
            return true;
        }
        let lexical = matches!(self.verb, Verb::Lexical(_));
        let plural = lexical && self.flags & THIRD_VERB == 0 || matches!(target, "were" | "are" | "have" | "do");
        // "The waves of wind that tear across"; "tales of his cruelty, that were circulated".
        if plural
            && matches!(previous, "who" | "which" | "that")
            && before.rev().skip(1).take(14).any(|w| plural_noun(lower(w)))
        {
            return true;
        }
        let after = |distance: usize| words.get(self.at + distance).map_or("", lower);
        // "To point out other people's errors was a duty"
        if matches!(target, "is" | "was" | "has")
            && lower(words.at(0)) == "to"
            && words
                .get(1)
                .is_some_and(|w| tags(lower(w)) & (FINITE | THIRD_VERB) == FINITE && determiner(lower(w)) == 0)
        {
            return true;
        }
        // "There was Hands, already halfway towards me"
        if previous == "there"
            && words.get(self.at + 1).is_some_and(|name| super::title_case(doc.text(name.span)))
            && words.get(self.at + 2).is_none_or(|next| gap(doc, words.at(self.at + 1), next) != Some(""))
        {
            return true;
        }
        if lexical {
            // "That delicate poise and transition which determine"
            let pair = self.flags & THIRD_VERB == 0
                && matches!(previous, "who" | "which" | "that")
                && before.len().checked_sub(3).is_some_and(|at| lower(before.at(at)) == "and");
            return pair
                || target == "even"
                || target == "like" && matches!(previous, "something" | "anything" | "nothing" | "everything")
                || target == "believe" && matches!(previous, "make" | "makes" | "made" | "making")
                || self.flags & THIRD_VERB == 0 && matches!(previous, "god" | "lord" | "heaven" | "heavens" | "devil");
        }
        if !matches!(target, "were" | "are" | "have" | "do") {
            return false;
        }
        let noun = |word: &str| tags(word) & (SINGULAR | PLURAL | PROPER) != 0 || tags(word) == 0;
        let joined = |words: Words<'_>| words.map(lower).any(|w| w == "and");
        match previous {
            // "They asked who were there"; "a certainty and a neatness that were a pleasure".
            "who" | "which" | "that" => {
                !noun(back(2)) && previous == "who" || joined(before.slice(before.len().saturating_sub(8)..))
            }
            "as" => target == "were",
            "there" => {
                let rest = words.slice(self.at + 1..);
                let list = rest.slice(..rest.len().min(12));
                // "There were a dozen different dishes"
                let counted = matches!(after(1), "a" | "an" | "half")
                    && (matches!(
                        after(2),
                        "a" | "dozen"
                            | "couple"
                            | "few"
                            | "number"
                            | "lot"
                            | "handful"
                            | "score"
                            | "hundred"
                            | "thousand"
                            | "million"
                            | "pair"
                            | "bunch"
                    ) || matches!(after(2), "good" | "great") && matches!(after(3), "many" | "deal" | "number"));
                counted
                    || joined(list)
                    || list
                        .windows(2)
                        .take(5)
                        .any(|pair| gap(doc, pair.at(0), pair.at(1)).is_some_and(|g| g.contains(',')))
            }
            _ => {
                let unreal = target == "were"
                    && before
                        .map(lower)
                        .any(|w| matches!(w, "unless" | "lest" | "though" | "if" | "would" | "whether" | "case"));
                let people = back(2) == "the" && tags(previous) & (ADJECTIVE | PARTICIPLE) != 0
                    || back(2) == "the" && matches!(previous, "living" | "dead" | "poor" | "rich" | "wounded");
                let pair = noun(previous)
                    && (back(2) == "and" && noun(back(3))
                        || determiner(back(2)) != 0 && back(3) == "and" && noun(back(4)));
                // "Standing on this were the shapes of the harpooneers"
                let first = lower(words.at(0));
                let fronted = matches!(target, "were" | "are")
                    && (preposition(first)
                        || tags(first) & PARTICIPLE != 0
                        || tags(first) == 0 && first.ends_with("ing"))
                    && self.at > 1
                    && words
                        .slice(self.at + 1..)
                        .take(4)
                        .take_while(|&w| !preposition(lower(w)))
                        .any(|w| plural_noun(lower(w)));
                unreal || people || pair || fronted
            }
        }
    }

    /// The target may finish the noun phrase its supposed subject began: "a pink flush upon".
    fn completes_phrase(&self, doc: &Document, words: Words<'_>, head: usize) -> bool {
        if self.at == 0 || unambiguous_object(doc, words, self.at) {
            return false;
        }
        // An unattested verb form ("array") is as likely to be a noun here.
        let nominal = self.flags & (SINGULAR | PLURAL) != 0 || self.flags & (super::FINITE | THIRD_VERB) == 0;
        let previous = lower(words.at(self.at - 1));
        if nominal
            && self.at > 1
            && determiner(lower(words.at(self.at - 2))) != 0
            && (tags(previous) & ADJECTIVE != 0 || previous.contains('-'))
        {
            return true;
        }
        if head + 1 != self.at {
            return false;
        }
        let subject = previous;
        if words.get(self.at + 1).is_some_and(|next| lower(next) == "of")
            && (determiner(subject) != 0 || subject.ends_with("ing"))
        {
            return true;
        }
        nominal
            && (subject == "one"
                || subject.ends_with("ing")
                    && tags(subject) & PARTICIPLE != 0
                    && words.get(self.at + 1).is_some_and(|next| preposition(lower(next))))
    }

    /// The target may close a compound with the noun before it: "one city block", "the delivery
    /// man outfit he wore". Only a word without evidence of use as a verb is taken for a noun.
    fn ends_compound(&self, doc: &Document, words: Words<'_>, start: usize) -> bool {
        let Some(previous) = self.at.checked_sub(1).map(|at| lower(words.at(at))) else { return false };
        let next = words.get(self.at + 1).filter(|&next| gap(doc, self.target, next) == Some(""));
        // "A spotlight worry Jason"
        let named = next.is_some_and(|next| super::title_case(doc.text(next.span)) && lower(next) != "i");
        if self.flags & (super::FINITE | THIRD_VERB) != 0
            || pronoun(previous).is_some()
            || tags(previous) & SINGULAR == 0
            || unambiguous_object(doc, words, self.at)
            || named
        {
            return false;
        }
        if self.flags & SINGULAR != 0 {
            return true;
        }
        let Some(next) = next else {
            // "Working on a teleportation spell, he", not "The boy flirt."
            return words
                .slice(start..self.at - 1)
                .rev()
                .find(|&w| determiner(lower(w)) == 0 && tags(lower(w)) & ADJECTIVE == 0)
                .is_some_and(|w| preposition(lower(w)));
        };
        matches!(lower(next), "of" | "i" | "he" | "she" | "we" | "they")
            || noun_compound(doc, words, self.at) && nominal_continuation(doc, words, self.at)
    }

    fn add_finite(
        &self,
        lattice: &mut Lattice<'a>,
        span: Span,
        relation: AgreementRelation,
        person: AgreementPerson,
        number: AgreementNumber,
        support: i16,
    ) {
        let subject = AgreementController { span, person, number, relation };
        self.add_path(lattice, subject, self.verb.form(lower(self.target), subject.form_class()), support);
    }

    fn add_path(&self, lattice: &mut Lattice<'a>, subject: AgreementController, form: &'a str, support: i16) {
        if form.is_empty() {
            lattice.keep(AgreementRole::Unresolved, support);
            return;
        }
        lattice.push(Path {
            role: AgreementRole::Finite,
            subject: Some(subject),
            replacement: (form != lower(self.target)).then_some(form),
            support,
        });
    }

    fn rank(&self, lattice: &Lattice<'a>, scores: &Scores) -> Ranking<'a> {
        let mut ranking = Ranking { keep: UNRESOLVED, keep_score: DEFAULT_SUPPORT, repair: None, margin: None };
        let mut best = i16::MIN;
        let mut second = i16::MIN;
        for (index, &path) in lattice.paths().iter().enumerate() {
            let score = scores.at(index, path);
            if path.replacement.is_none() {
                if score >= ranking.keep_score {
                    ranking.keep = path;
                    ranking.keep_score = score;
                }
            } else if !lattice.saturated {
                if score > best {
                    if ranking.repair.is_some_and(|p| p.replacement != path.replacement) {
                        second = best;
                    }
                    best = score;
                    ranking.repair = Some(path);
                } else if ranking.repair.is_some_and(|p| p.replacement != path.replacement) {
                    second = second.max(score);
                }
            }
        }
        if ranking.repair.is_some() {
            ranking.margin = Some(best - second.max(ranking.keep_score));
        }
        ranking
    }

    fn assess(
        &self,
        doc: &Document,
        p: &Paragraph,
        config: &crate::AnalysisConfig,
    ) -> (Lattice<'a>, Ranking<'a>, Scores, bool) {
        let mut lattice = self.lattice(doc, p, config.agreement_in_quotes);
        if matches!(
            config.agreement_strategy,
            AgreementStrategy::Contextual
                | AgreementStrategy::ContextualAlways
                | AgreementStrategy::ContextualStructure
        ) {
            contextual::expand(self, doc, p, &mut lattice);
            let use_model = match config.agreement_strategy {
                AgreementStrategy::ContextualAlways => true,
                AgreementStrategy::Contextual => {
                    !lattice.saturated && lattice.paths().iter().any(|p| p.replacement.is_some())
                }
                _ => false,
            };
            let scores =
                if use_model { Scores::Contextual(contextual::score(self, doc, &lattice)) } else { Scores::Grammar(0) };
            let ranking = self.rank(&lattice, &scores);
            return (lattice, ranking, scores, use_model);
        }
        let roles_compete = lattice.paths().iter().any(|p| p.role == AgreementRole::Noun)
            && lattice.paths().iter().any(|p| p.role == AgreementRole::Finite);
        let use_model = match config.agreement_strategy {
            AgreementStrategy::Incumbent | AgreementStrategy::Lattice => false,
            AgreementStrategy::Learned => true,
            AgreementStrategy::Selective => {
                roles_compete
                    && lattice.paths().iter().any(|p| p.replacement.is_some())
                    && self
                        .rank(&lattice, &Scores::Grammar(-model::MAX_ADJUSTMENT))
                        .permits(config.agreement_min_margin)
                        != self
                            .rank(&lattice, &Scores::Grammar(model::MAX_ADJUSTMENT))
                            .permits(config.agreement_min_margin)
            }
            AgreementStrategy::Contextual
            | AgreementStrategy::ContextualAlways
            | AgreementStrategy::ContextualStructure => false,
        };
        let adjustment = use_model.then(|| {
            let score = model::adjustment(doc, self.sentence, self.at, self.verb);
            if roles_compete {
                score
            } else {
                std::hint::black_box(score);
                0
            }
        });
        let scores = Scores::Grammar(adjustment.unwrap_or_default());
        let ranking = self.rank(&lattice, &scores);
        (lattice, ranking, scores, use_model)
    }
}

pub(crate) struct Check {
    pub decision: Decision,
    pub subject: Option<AgreementController>,
    pub model_used: bool,
}

/// The decision for the verb at `at`. A repair is withdrawn when the part-of-speech tagger reads the word as
/// something other than a verb after a word that cannot be its subject, such as the noun in "this vow".
pub(crate) fn check(
    doc: &Document,
    p: &Paragraph,
    s: SentenceRef<'_>,
    at: usize,
    config: &crate::AnalysisConfig,
    tags: &OnceLock<Tags>,
) -> Check {
    let check = decide(doc, p, s, at, config);
    match check.decision {
        Decision::Repair { span, .. } if tags.get_or_init(|| Tags::of(&doc.prose, s)).not_verb(s.span.start, span) => {
            Check { decision: Decision::Abstain, subject: None, model_used: check.model_used }
        }
        _ => check,
    }
}

fn decide(doc: &Document, p: &Paragraph, s: SentenceRef<'_>, at: usize, config: &crate::AnalysisConfig) -> Check {
    if config.agreement_strategy == AgreementStrategy::Incumbent {
        return Check {
            decision: super::observe(doc, p, s, at, config.agreement_in_quotes),
            subject: None,
            model_used: false,
        };
    }
    let outside = Check { decision: Decision::OutsideScope, subject: None, model_used: false };
    let Some(site) = Site::new(p, s, at) else { return outside };
    let (_, ranking, _, model_used) = site.assess(doc, p, config);
    let mut check = Check { decision: Decision::Abstain, subject: None, model_used };
    match ranking.outcome(config.agreement_min_margin) {
        AgreementOutcome::Keep => check.decision = Decision::Accepted,
        AgreementOutcome::Repair => {
            if let Some(path) = ranking.repair
                && let Some(subject) = path.subject
                && let Some(replacement) = path
                    .replacement
                    .and_then(|form| preserve_form(doc.text(site.target.span), lower(site.target), form))
            {
                check.subject = Some(subject);
                check.decision = Decision::Repair { span: site.target.span, subject: subject.span, replacement };
            }
        }
        AgreementOutcome::Abstain => {}
    }
    check
}

pub(crate) fn explain(
    doc: &Document,
    p: &Paragraph,
    s: SentenceRef<'_>,
    at: usize,
    config: &crate::AnalysisConfig,
    revision: u64,
) -> Option<AgreementExplanation> {
    let site = Site::new(p, s, at)?;
    let (lattice, ranking, scores, model_used) = site.assess(doc, p, config);
    let mut outcome = ranking.outcome(config.agreement_min_margin);
    if outcome == AgreementOutcome::Repair && Tags::of(&doc.prose, s).not_verb(s.span.start, site.target.span) {
        outcome = AgreementOutcome::Abstain;
    }
    let form = |replacement| preserve_form(doc.text(site.target.span), lower(site.target), replacement);
    let mut readings = Vec::with_capacity(lattice.len);
    for (index, &path) in lattice.paths().iter().enumerate() {
        let replacement = path.replacement.and_then(form);
        if replacement.is_none() && path.replacement.is_some() {
            if ranking.repair == Some(path) && outcome == AgreementOutcome::Repair {
                outcome = AgreementOutcome::Abstain;
            }
            continue;
        }
        readings.push(AgreementReading {
            role: path.role,
            subject: path.subject,
            replacement,
            score: scores.at(index, path),
        });
    }
    readings.sort_by_key(|path| std::cmp::Reverse(path.score));
    Some(AgreementExplanation {
        revision,
        span: site.target.span,
        quoted: site.quoted,
        model_used,
        outcome,
        margin: ranking.margin,
        readings,
    })
}

fn for_subjects(doc: &Document, mut prefix: Words<'_>, mut add: impl FnMut(super::Subject, AgreementRelation)) {
    use AgreementRelation as Relation;

    while prefix.first().is_some_and(|w| matches!(lower(w), "and" | "but" | "then" | "yet")) {
        prefix = prefix.slice(1..);
    }
    if let Some(head) = noun_phrase(doc, prefix, true)
        .or_else(|| extended_subject(doc, prefix))
        .or_else(|| participial_subject(doc, prefix))
    {
        add(head, Relation::Subject);
    }
    if let Some((last, before)) = prefix.split_last()
        && pronoun(lower(last)).is_some()
        && noun_phrase(doc, before, false).is_some()
        && let Some(head) = nominal(doc, prefix.slice(before.len()..))
    {
        add(head, Relation::Relative);
    }
    if let Some((marker, antecedent)) = prefix.split_last()
        && relativizer(lower(marker))
        && lower(marker) != "whom"
        && let Some(last) = antecedent.last()
        && pronoun(lower(last)).is_none()
    {
        let mut outer = false;
        for (i, word) in antecedent.enumerate() {
            if determiner(lower(word)) != 0
                && let Some(head) = noun_phrase(doc, antecedent.slice(i..), false)
            {
                add(head, Relation::Relative);
                outer |= head.head != last.span;
            }
        }
        if (!outer || antecedent.map(lower).any(preposition))
            && let Some(head) = nominal(doc, antecedent.slice(antecedent.len() - 1..))
        {
            add(head, Relation::Relative);
        }
    }

    let mut clause_start = 0;
    for (i, w) in prefix.enumerate().take(prefix.len().saturating_sub(1)) {
        let tail = prefix.slice(i + 1..);
        let follower = lower(tail.at(0));
        let last = i.checked_sub(1).map(|j| lower(prefix.at(j)));
        let complete = match lower(w) {
            "that" => {
                (pronoun(follower).is_some()
                    || determiner(follower) != 0
                    || super::title_case(doc.text(tail.at(0).span)))
                    && last.is_some_and(|word| !preposition(word))
            }
            "because" | "although" | "if" | "when" | "while" | "unless" | "whether" => true,
            "what" => i != 0 && (pronoun(follower).is_some() || nominal(doc, tail.slice(..1)).is_some()),
            "and" | "but" => super::has_finite_clause(doc, prefix.slice(clause_start..i)),
            word => {
                pronoun(follower).is_some()
                    && embedding_verb(word)
                    && noun_phrase(doc, trim_adverbs(prefix.slice(clause_start..i)), false).is_some()
            }
        };
        if complete {
            clause_start = i + 1;
            if let Some(head) = noun_phrase(doc, tail, true).or_else(|| extended_subject(doc, tail)) {
                add(head, Relation::Subject);
            }
        } else if lower(w) == "and"
            && let Some(head) = coordinated(doc, prefix.slice(clause_start..i), tail)
        {
            add(head, Relation::Coordinated);
        }
    }
}

/// A modal before a conjunction can govern the next clause too: "nothing could console and nothing appease her".
fn elided_modal(prefix: Words<'_>) -> bool {
    prefix
        .map(lower)
        .rposition(|w| matches!(w, "and" | "or" | "nor" | "but"))
        .is_some_and(|i| prefix.slice(..i).any(|w| verb_requires_base(lower(w))))
}

/// Whether the prefix is one thing described by a pair: "my breakfast of bacon and eggs".
fn one_of_a_pair(prefix: Words<'_>) -> bool {
    prefix.map(lower).position(preposition).is_some_and(|at| {
        at.checked_sub(1).is_some_and(|head| tags(lower(prefix.at(head))) & (SINGULAR | PLURAL) == SINGULAR)
            && prefix.slice(at..).any(|w| lower(w) == "and")
    })
}

/// "Mr. Bingley's heart" and "their ways, their conduct" hide the real subject left of the boundary.
fn boundary_hides_subject(doc: &Document, words: Words<'_>, start: usize) -> bool {
    let before = gap(doc, words.at(start - 1), words.at(start));
    if before == Some(".") {
        return true;
    }
    if before != Some(",") || determiner(lower(words.at(start))) == 0 {
        return false;
    }
    let left = left_boundary(&doc.prose, words, start - 1).unwrap_or(start - 1);
    let item = words.slice(left..start);
    determiner(lower(item.at(0))) != 0
        && (noun_phrase(doc, item, false).is_some() || extended_subject(doc, item).is_some())
}

fn coordinated_names(doc: &Document, prefix: Words<'_>) -> bool {
    let titled = |word: WordRef<'_>| super::title_case(doc.text(word.span)) && pronoun(lower(word)).is_none();
    let end = prefix.len();
    end >= 3 && lower(prefix.at(end - 2)) == "and" && titled(prefix.at(end - 3)) && titled(prefix.at(end - 1))
}

fn participial_subject(doc: &Document, words: Words<'_>) -> Option<super::Subject> {
    // "I sat on the front" is a clause; a pronoun takes no reduced relative.
    if words.first().is_some_and(|w| pronoun(lower(w)).is_some()) {
        return None;
    }
    for (i, suffix) in words.windows(2).enumerate().skip(1) {
        let object = words.slice(i + 2..);
        if adjunct_preposition(lower(suffix.at(1)))
            && tags(lower(suffix.at(0))) & PARTICIPLE != 0
            && (extended_subject(doc, object).is_some() || nominalized_adjective(object))
        {
            return noun_phrase(doc, words.slice(..i), false).or_else(|| extended_subject(doc, words.slice(..i)));
        }
    }
    None
}

fn trim_adverbs(words: Words<'_>) -> Words<'_> {
    // Existential "that there were" has no demonstrative subject to uncover.
    let end = words.len();
    if end >= 2 && lower(words.at(end - 2)) == "that" && lower(words.at(end - 1)) == "there" {
        return words;
    }
    let trimmed = words
        .rev()
        .take(3)
        .take_while(|&word| {
            let word = lower(word);
            matches!(word, "not" | "never")
                || determiner(word) == 0
                    && !relativizer(word)
                    && !adjunct_preposition(word)
                    && tags(word) & (ADVERB | SINGULAR | PLURAL) == ADVERB
        })
        .count();
    words.slice(..words.len() - trimmed)
}

fn extended_subject(doc: &Document, words: Words<'_>) -> Option<super::Subject> {
    let first = lower(words.first()?);
    let nominal_groups = |words: Words<'_>| -> Option<super::Subject> {
        let mut ends = words
            .enumerate()
            .filter_map(|(i, word)| adjunct_preposition(lower(word)).then_some(i))
            .chain([words.len()]);
        let mut end = ends.next()?;
        let head = extended_nominal(doc, words.slice(..end))?;
        for next in ends {
            let group = words.slice(end + 1..next);
            end = next;
            if extended_nominal(doc, group).is_none() && !nominalized_adjective(group) {
                return None;
            }
        }
        Some(head)
    };
    if adjunct_preposition(first) {
        for (i, word) in words.enumerate().skip(2) {
            if (pronoun(lower(word)).is_some() || determiner(lower(word)) != 0)
                && nominal_groups(words.slice(1..i)).is_some()
                && let Some(head) = nominal_groups(words.slice(i..))
            {
                return Some(head);
            }
        }
        None
    } else {
        nominal_groups(words)
    }
}

fn nominalized_adjective(words: Words<'_>) -> bool {
    words.len() == 2
        && determiner(lower(words.at(0))) != 0
        && tags(lower(words.at(1))) & (ADJECTIVE | FINITE) == ADJECTIVE
}

fn adjunct_preposition(word: &str) -> bool {
    preposition(word)
        || matches!(word, "amid" | "amidst" | "across" | "against" | "among" | "during" | "through" | "throughout")
}

fn extended_nominal(doc: &Document, words: Words<'_>) -> Option<super::Subject> {
    if let Some(head) = nominal(doc, words) {
        return Some(head);
    }
    let (first, tail) = words.split_first()?;
    let det = determiner(lower(first));
    let (head, modifiers) = if det != 0 { tail.split_last()? } else { words.split_last()? };
    let name = lower(head);
    let flags = tags(name);
    if modifiers.is_empty()
        || modifiers.len() > 5
        || flags & (SINGULAR | PLURAL) == 0
        || collective(name)
        || super::title_case(doc.text(head.span))
        || flags & FINITE != 0 && flags & USUALLY_NOUN == 0
    {
        return None;
    }
    let mut numbers = flags & if det == 0 { SINGULAR | PLURAL } else { det };
    for (i, w) in modifiers.enumerate() {
        let word = lower(w);
        let flags = tags(word);
        if det != 0 && matches!(word, "many" | "several" | "few" | "fewer") {
            numbers &= PLURAL;
        } else if flags & (ADVERB | SINGULAR | PLURAL) == ADVERB
            && modifiers.get(i + 1).is_some_and(|w| tags(lower(w)) & (ADJECTIVE | PARTICIPLE) != 0)
        {
            continue;
        } else if (flags & (ADJECTIVE | PARTICIPLE) == 0 && !(det != 0 && word.contains('-')))
            || pronoun(word).is_some()
            || determiner(word) != 0
        {
            return None;
        }
    }
    let person = match numbers {
        SINGULAR => Person::Third,
        PLURAL => Person::Other,
        _ => return None,
    };
    Some(super::Subject { head: head.span, person: Some(person) })
}

fn nominal_continuation(doc: &Document, words: Words<'_>, at: usize) -> bool {
    for i in at + 1..words.len().min(at + 7) {
        let word = lower(words.at(i));
        if gap(doc, words.at(i - 1), words.at(i)).is_none_or(|s| !s.is_empty())
            || relativizer(word)
            || matches!(word, "and" | "or" | "but" | "because" | "if" | "when")
        {
            break;
        }
        if Verb::aux(word).is_some()
            || verb_requires_base(word)
            || tags(word) & (THIRD_VERB | SINGULAR | PLURAL) == THIRD_VERB
        {
            return true;
        }
    }
    false
}

fn proper_phrase(doc: &Document, words: Words<'_>, index: usize) -> bool {
    let word = words.at(index);
    let titled = |word: WordRef<'_>| super::title_case(doc.text(word.span));
    titled(word)
        && (words.get(index + 1).is_some_and(|next| titled(next) && gap(doc, word, next) == Some(""))
            || index > 0 && titled(words.at(index - 1)) && gap(doc, words.at(index - 1), word) == Some(""))
}

fn multiple_quantity_readings(doc: &Document, sentence: SentenceRef<'_>, index: usize) -> bool {
    let words = sentence.words;
    if matches!(
        lower(words.at(index)),
        "ton" | "tons" | "dozen" | "bunch" | "kind" | "sort" | "range" | "variety" | "proportion"
    ) && words.get(index + 1).is_some_and(|w| lower(w) == "of")
    {
        return true;
    }
    if matches!(lower(words.at(index)), "hundred" | "thousand" | "million") {
        return true;
    }
    if matches!(lower(words.at(index)), "days" | "hours" | "miles" | "minutes" | "dollars" | "years" | "weeks") {
        let start = index.checked_sub(1).map_or(sentence.span.start, |i| words.at(i).span.end);
        let gap = Span::new(start, words.at(index).span.start);
        return gap.len() <= MAX_GAP && gap.slice(&doc.prose).bytes().any(|c| c.is_ascii_digit());
    }
    false
}

fn noun_compound(doc: &Document, words: Words<'_>, at: usize) -> bool {
    words
        .get(at + 1)
        .is_some_and(|next| tags(lower(next)) & (SINGULAR | PLURAL) != 0 && gap(doc, words.at(at), next) == Some(""))
}

fn unambiguous_object(doc: &Document, words: Words<'_>, at: usize) -> bool {
    words.get(at + 1).is_some_and(|next| {
        (determiner(lower(next)) != 0 || matches!(lower(next), "me" | "him" | "us" | "them"))
            && gap(doc, words.at(at), next) == Some("")
    })
}

fn embedding_verb(word: &str) -> bool {
    matches!(
        word,
        "say"
            | "says"
            | "said"
            | "think"
            | "thinks"
            | "thought"
            | "know"
            | "knows"
            | "knew"
            | "believe"
            | "believes"
            | "believed"
            | "hope"
            | "hopes"
            | "hoped"
            | "wish"
            | "wishes"
            | "wished"
    )
}

fn coordinated(doc: &Document, first: Words<'_>, second: Words<'_>) -> Option<super::Subject> {
    let a = lower(first.first()?);
    let b = lower(second.first()?);
    if !((determiner(a) != 0 && determiner(b) != 0) || a != b && pronoun(a).is_some() && pronoun(b).is_some()) {
        return None;
    }
    let head = noun_phrase(doc, first, false)?;
    noun_phrase(doc, second, false)?;
    Some(head)
}

fn gap<'a>(doc: &'a Document, left: WordRef<'_>, right: WordRef<'_>) -> Option<&'a str> {
    let span = Span::new(left.span.end, right.span.start);
    (span.len() <= MAX_GAP).then(|| span.slice(&doc.prose).trim())
}

/// Whether a word can be a plural noun, including one listed as a verb ("waves") or not at all.
fn plural_noun(word: &str) -> bool {
    match super::entry(word) {
        Some((_, flags, singular)) => {
            flags & (SINGULAR | PLURAL) == PLURAL || flags & THIRD_VERB != 0 && tags(singular) & SINGULAR != 0
        }
        None => {
            word.len() > 3 && word.ends_with('s') && !["ss", "us", "is", "'s"].iter().any(|end| word.ends_with(end))
        }
    }
}

fn contracted_modal(word: &str) -> bool {
    word.split_once('\'').is_some_and(|(base, tail)| pronoun(base).is_some() && matches!(tail, "ll" | "d"))
}

fn object_complement(prefix: Words<'_>) -> bool {
    let Some((object, before)) = prefix.split_last() else { return false };
    let Some((governor, left)) = before.split_last() else { return false };
    let governor = lower(governor);
    // "A scientist who helped launch the robots"
    if matches!(lower(object), "help" | "helps" | "helped" | "helping") {
        return true;
    }
    // "A career of making people laugh", "feeling relief wash over me"
    if matches!(governor, "making" | "letting" | "feeling" | "hearing" | "seeing" | "watching")
        && tags(lower(object)) & (SINGULAR | PLURAL) != 0
    {
        return true;
    }
    (!left.is_empty() || matches!(governor, "let" | "lets" | "make" | "help"))
        && matches!(lower(object), "me" | "him" | "her" | "us" | "them" | "you" | "it")
        && matches!(
            governor,
            "let"
                | "lets"
                | "letting"
                | "make"
                | "makes"
                | "made"
                | "making"
                | "help"
                | "helps"
                | "helped"
                | "helping"
                | "see"
                | "sees"
                | "saw"
                | "seeing"
                | "hear"
                | "hears"
                | "heard"
                | "hearing"
                | "watch"
                | "watches"
                | "watched"
                | "watching"
        )
}

/// Whether the clause so far ends with what someone saw, heard, or felt: "he felt her voice touch".
fn perceived(prefix: Words<'_>) -> bool {
    for (distance, word) in prefix.rev().take(6).enumerate() {
        let word = lower(word);
        if distance > 0
            && matches!(
                word,
                "see"
                    | "sees"
                    | "saw"
                    | "seen"
                    | "seeing"
                    | "hear"
                    | "hears"
                    | "heard"
                    | "hearing"
                    | "feel"
                    | "feels"
                    | "felt"
                    | "feeling"
                    | "watch"
                    | "watches"
                    | "watched"
                    | "watching"
                    | "notice"
                    | "noticed"
            )
        {
            // "Everyone who has seen the film love it"
            return !prefix.slice(..prefix.len() - distance - 1).any(|w| relativizer(lower(w)));
        }
        let described = determiner(word) != 0 || tags(word) & (SINGULAR | PLURAL | ADJECTIVE | PROPER) != 0;
        if !described || relativizer(word) {
            return false;
        }
    }
    false
}

fn existential_reading(
    doc: &Document,
    s: SentenceRef<'_>,
    start: usize,
    at: usize,
    verb: Verb,
) -> Option<super::Subject> {
    if !matches!(verb, Verb::Be | Verb::Was) {
        return None;
    }
    let words = s.words;
    // "If there was they might have stopped me" leaves out what there was.
    if at > 0
        && lower(words.at(at - 1)) == "there"
        && words.get(at + 1).is_some_and(|next| matches!(lower(next), "i" | "he" | "she" | "we" | "they"))
    {
        return None;
    }
    if at > 0
        && let Some(reading) = existential(doc, words, start, at, verb)
    {
        return Some(reading);
    }
    let prefix = trim_adverbs(words.slice(start..at));
    let there = |word: WordRef<'_>| lower(word) == "there";
    let forward = prefix.split_last().is_some_and(|(last, left)| {
        there(last) && (left.is_empty() || left.last().is_some_and(|w| embedding_verb(lower(w))))
    });
    let inversion = (at == start || at == start + 1 && interrogative(lower(words.at(start))))
        && words.get(at + 1).is_some_and(there)
        && question_mark(doc, s);
    if !forward && !inversion {
        return None;
    }
    let from = at + if inversion { 2 } else { 1 };
    existential_tail(doc, words, from)
}

fn interrupted(doc: &Document, words: Words<'_>, at: usize) -> Option<super::Subject> {
    if at < 3 {
        return None;
    }
    let close = gap(doc, words.at(at - 1), words.at(at))?;
    if !matches!(close, "," | ")") {
        return None;
    }
    let left = if gap(doc, words.at(at - 2), words.at(at - 1))? == "(" {
        at - 1
    } else {
        left_boundary(&doc.prose, words, at - 1)?
    };
    if left == 0 {
        return None;
    }
    let open = gap(doc, words.at(left - 1), words.at(left))?;
    let start = if left == 1 { 0 } else { left_boundary(&doc.prose, words, left - 1)? };
    if (open, close) == ("(", ")") {
        return noun_phrase(doc, words.slice(start..left), true);
    }
    if (open, close) != (",", ",") {
        return None;
    }
    let adjunct = words.slice(left..at);
    let skip = match lower(adjunct.at(0)) {
        "like" | "including" => 1,
        "along" | "together" if adjunct.get(1).is_some_and(|w| lower(w) == "with") => 2,
        "as" if adjunct.get(1).is_some_and(|w| lower(w) == "well")
            && adjunct.get(2).is_some_and(|w| lower(w) == "as") =>
        {
            3
        }
        _ => return None,
    };
    noun_phrase(doc, adjunct.slice(skip..), false)?;
    noun_phrase(doc, words.slice(start..left), true)
}

fn inverted(doc: &Document, s: SentenceRef<'_>, start: usize, at: usize, verb: Verb) -> Option<super::Subject> {
    let words = s.words;
    if matches!(verb, Verb::Lexical(_))
        || !(at == start || at == start + 1 && interrogative(lower(words.at(start))))
        || !question_mark(doc, s)
    {
        return None;
    }
    let following = words.slice(at + 1..);
    let mut best: Option<super::Subject> = None;
    for (i, word) in following.take(7).enumerate() {
        if !gap(doc, words.at(at + i), word)?.is_empty() {
            break;
        }
        if i == 0 {
            continue;
        }
        let next = lower(word);
        let flags = tags(next);
        let predicate = match verb {
            Verb::Be | Verb::Was => {
                flags & (ADJECTIVE | PARTICIPLE) != 0
                    || determiner(next) != 0
                    || preposition(next)
                    || matches!(next, "here" | "there" | "okay")
            }
            Verb::Do => flags & (FINITE | THIRD_VERB) == FINITE || matches!(next, "do" | "have"),
            Verb::Have => flags & PARTICIPLE != 0 || next == "been",
            Verb::Lexical(_) => false,
        };
        if predicate && let Some(head) = noun_phrase(doc, following.slice(..i), false) {
            if best.is_some_and(|other| other.person != head.person) {
                return None;
            }
            best = Some(head);
        }
    }
    best
}

fn interrogative(word: &str) -> bool {
    matches!(word, "why" | "how" | "when" | "where")
}

fn question_mark(doc: &Document, sentence: SentenceRef<'_>) -> bool {
    sentence.span.slice(&doc.prose).trim_end_matches(['"', '\'', '”', '’', '»']).ends_with('?')
}

fn hypothetical(prefix: Words<'_>) -> bool {
    prefix.map(lower).any(|word| {
        matches!(
            word,
            "if" | "whether" | "though" | "lest" | "wish" | "wishes" | "wished" | "suppose" | "supposing" | "imagine"
        )
    })
}

fn imperative_object(doc: &Document, words: Words<'_>, first: usize, at: usize) -> bool {
    if at <= first || at - first > 6 || tags(lower(words.at(first))) & (FINITE | THIRD_VERB) != FINITE {
        return false;
    }
    let object_end = at + 1;
    let next = words.get(object_end);
    let valid_end = next.is_none_or(|next| {
        gap(doc, words.at(at), next).is_some_and(|s| s.starts_with([',', '.', '!', '?', ';']))
            || preposition(lower(next))
            || tags(lower(next)) & ADVERB != 0
    });
    valid_end && nominal(doc, words.slice(first + 1..object_end)).is_some()
}

fn loose_lexical_slot(doc: &Document, words: Words<'_>, start: usize, at: usize, head: super::Subject) -> bool {
    let Some(next) = words.get(at + 1) else { return false };
    let object = matches!(lower(next), "me" | "us" | "him" | "her" | "them" | "it")
        || pronoun(lower(words.at(start))).is_some() && determiner(lower(next)) != 0;
    object
        && head.person.is_some()
        && (pronoun(lower(words.at(start))).is_some() || determiner(lower(words.at(start))) != 0)
        && gap(doc, words.at(at), next) == Some("")
        && !competing_nominal(doc, words, start, at)
}

#[cfg(test)]
pub(super) fn model_verb(word: &str) -> Option<Verb> {
    Verb::aux(word).or_else(|| {
        let (_, _, alternate) = entry(word)?;
        (!alternate.is_empty()).then_some(Verb::Lexical(alternate))
    })
}
