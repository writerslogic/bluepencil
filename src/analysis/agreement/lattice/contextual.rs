use super::super::{ADJECTIVE, ADVERB, FINITE, PARTICIPLE, PAST, PLURAL, SINGULAR, THIRD_VERB, USUALLY_NOUN};
use super::{
    AgreementController, AgreementNumber, AgreementPerson, AgreementRelation, AgreementRole, Lattice, MAX_READINGS,
    Path, Person, Site, Verb, auxiliary, determiner, left_boundary, lower, nominal, preposition, pronoun, relativizer,
    tags, verb_requires_base,
};
use crate::{Document, Paragraph, Span, Word};

const WEIGHTS: &[u8; 32768] = include_bytes!("../../../../data/agreement_repair_weights.bin");
const ATTACHMENT: &[u8; WEIGHTS.len()] = include_bytes!("../../../../data/agreement_attachment_weights.bin");
const SUBJECT_WINDOW: usize = 12;
const EXTRA_READINGS: usize = 4;

pub(super) fn expand<'a>(site: &Site<'a>, doc: &Document, paragraph: &Paragraph, lattice: &mut Lattice<'a>) {
    use AgreementRole::{BareComplement, Infinitive, ProtectedQuotation};

    if lattice.saturated
        || lattice
            .paths()
            .iter()
            .any(|p| matches!(p.role, ProtectedQuotation | Infinitive) || p.role == BareComplement && p.support >= 26)
    {
        return;
    }
    let words = &site.sentence.words;
    let Some(start) = left_boundary(&doc.prose, words, site.at) else { return };
    let stop = (lattice.len + EXTRA_READINGS).min(MAX_READINGS);
    for index in (start.max(site.at.saturating_sub(SUBJECT_WINDOW))..site.at).rev() {
        if lattice.len == stop {
            break;
        }
        let word = &words[index];
        if paragraph.quoted_at(word.span.start) != site.quoted {
            break;
        }
        let from = index.checked_sub(1).filter(|&i| i >= start && determiner(lower(&words[i])) != 0);
        let number = from
            .and_then(|i| nominal(doc, &words[i..=index]))
            .or_else(|| nominal(doc, &words[index..=index]))
            .and_then(|head| head.person);
        let (person, number) = match (lower(word), number) {
            ("you", _) => (AgreementPerson::Second, AgreementNumber::Either),
            ("they", _) => (AgreementPerson::Third, AgreementNumber::Either),
            ("we", _) => (AgreementPerson::First, AgreementNumber::Plural),
            (_, Some(Person::First)) => (AgreementPerson::First, AgreementNumber::Singular),
            (_, Some(Person::Third)) => (AgreementPerson::Third, AgreementNumber::Singular),
            (_, Some(Person::Other)) => (AgreementPerson::Third, AgreementNumber::Plural),
            (_, None) => continue,
        };
        if lattice.paths().iter().any(|p| {
            p.subject.is_some_and(|head| head.span == word.span && head.person == person && head.number == number)
        }) {
            continue;
        }
        let subject = AgreementController { span: word.span, person, number, relation: AgreementRelation::Subject };
        site.add_path(lattice, subject, site.verb.form(lower(site.target), subject.form_class()), 7);
    }
}

pub(super) fn score(site: &Site<'_>, doc: &Document, lattice: &Lattice<'_>) -> [i16; MAX_READINGS] {
    let context = Context::new(site, doc, lattice);
    let prior = context.features.weighted_sum(WEIGHTS);
    let mut attachments = [0; MAX_READINGS];
    let mut unchanged = i32::MIN;
    if lattice.paths().iter().any(|path| path.replacement.is_some()) {
        let common = context.attachment.weighted_sum(ATTACHMENT);
        for (index, path) in lattice.paths().iter().enumerate() {
            if let Some(head) = path.subject {
                attachments[index] = common + context.controller(head, path.support).weighted_sum(ATTACHMENT);
                if path.replacement.is_none() {
                    unchanged = unchanged.max(attachments[index]);
                }
            }
        }
    }
    let mut scores = [0; MAX_READINGS];
    for (index, (slot, path)) in scores.iter_mut().zip(lattice.paths()).enumerate() {
        *slot = match path.replacement {
            Some(form) => {
                let competing = unchanged.saturating_sub(attachments[index]).clamp(0, 96);
                let odds = prior + context.action(*path, form).weighted_sum(WEIGHTS) - competing;
                context.keep_score + 6 + (odds / 8).clamp(-64, 64) as i16
            }
            None => path.score(0),
        };
    }
    if lattice.paths().iter().all(|path| path.replacement.is_none()) {
        // The always-contextual comparison measures the full context prior at sites with no viable repair.
        std::hint::black_box((prior, context.attachment.weighted_sum(ATTACHMENT)));
    }
    scores
}

struct Features {
    values: [u16; 88],
    len: usize,
}

impl Features {
    fn new() -> Self {
        Self { values: [0; 88], len: 0 }
    }

    fn add(&mut self, seed: u32, bytes: &[u8]) {
        let hash = bytes.iter().fold(2_166_136_261 ^ seed, |h, &b| (h ^ u32::from(b)).wrapping_mul(16_777_619));
        self.values[self.len] = (hash & (WEIGHTS.len() as u32 - 1)) as u16;
        self.len += 1;
    }

    fn values(&self) -> &[u16] {
        &self.values[..self.len]
    }

    fn weighted_sum(&self, weights: &[u8; WEIGHTS.len()]) -> i32 {
        self.values().iter().map(|&index| i32::from(weights[index as usize] as i8)).sum()
    }
}

struct Context<'a, 'b> {
    site: &'b Site<'a>,
    doc: &'b Document,
    features: Features,
    attachment: Features,
    kind: u8,
    keep_score: i16,
    finite_keep: i16,
    roles: u8,
}

impl<'a, 'b> Context<'a, 'b> {
    fn new(site: &'b Site<'a>, doc: &'b Document, lattice: &Lattice<'_>) -> Self {
        let mut features = Features::new();
        let mut attachment = Features::new();
        let word = lower(site.target);
        let (kind, lemma) = match site.verb {
            Verb::Be => (1, "be"),
            Verb::Was => (2, "be"),
            Verb::Have => (3, "have"),
            Verb::Do => (4, "do"),
            Verb::Lexical(base) if site.flags & THIRD_VERB != 0 => (5, base),
            Verb::Lexical(_) => (5, word),
        };
        let words = &site.sentence.words;
        let at = site.at;
        let shape = shape(doc.text(site.target.span));
        let flags = site.flags & (SINGULAR | PLURAL | ADJECTIVE | ADVERB | PARTICIPLE | PAST | USUALLY_NOUN);
        let mut keep_score = 0;
        let mut finite_keep = 0;
        let mut roles = 0;
        for path in lattice.paths().iter().filter(|p| p.replacement.is_none()) {
            if path.role == AgreementRole::Finite {
                finite_keep = finite_keep.max(path.support);
            }
            keep_score = keep_score.max(path.support);
            if path.support >= 13 {
                roles |= match path.role {
                    AgreementRole::Noun | AgreementRole::Modifier => 1,
                    AgreementRole::Past | AgreementRole::Irrealis => 2,
                    AgreementRole::Imperative
                    | AgreementRole::BareComplement
                    | AgreementRole::Infinitive
                    | AgreementRole::Participle => 4,
                    AgreementRole::Unresolved => 8,
                    AgreementRole::Finite | AgreementRole::ProtectedQuotation => 0,
                };
            }
        }
        features.add(0, b"");
        features.add(1, &[kind]);
        features.add(2, lemma.as_bytes());
        features.add(3, word.as_bytes());
        features.add(4, &flags.to_le_bytes());
        features.add(5, &[kind, shape]);
        features.add(6, &[kind, site.quoted as u8]);
        features.add(7, &[kind, keep_score as u8]);
        features.add(8, &[kind, finite_keep as u8]);
        features.add(9, &[kind, roles]);
        features.add(10, &[kind, at.min(5) as u8, (words.len() - at - 1).min(5) as u8]);
        attachment.add(0, b"");
        attachment.add(1, &[kind]);
        attachment.add(2, lemma.as_bytes());
        attachment.add(3, &[kind, shape]);
        attachment.add(4, &[kind, at.min(4) as u8, (words.len() - at - 1).min(4) as u8]);

        let mut classes = [0; 7];
        let mut separators = [0; 7];
        for (i, offset) in [-3, -2, -1, 1, 2, 3, 4].into_iter().enumerate() {
            let Some(index) = at.checked_add_signed(offset) else { continue };
            let Some(token) = words.get(index) else { continue };
            let left = if offset < 0 { index } else { index - 1 };
            let separator = separator(doc, &words[left], &words[left + 1]);
            let class = class(token);
            let pattern = 16 + i as u32 * 5;
            features.add(pattern, &[class]);
            features.add(pattern + 1, &[kind, class, separator]);
            features.add(pattern + 2, lower(token).as_bytes());
            features.add(pattern + 3, &[shape_of(doc, token), class]);
            features.add(pattern + 4, &[u8::from(tags(lower(token)) & THIRD_VERB != 0), class]);
            attachment.add(pattern, &[kind, class, separator]);
            attachment.add(pattern + 1, lower(token).as_bytes());
            classes[i] = class;
            separators[i] = separator;
        }
        for (i, pair) in classes.windows(2).enumerate() {
            features.add(53 + i as u32, &[kind, pair[0], pair[1]]);
            attachment.add(53 + i as u32, &[kind, pair[0], pair[1]]);
        }
        features.add(60, &classes[1..5]);
        features.add(61, &separators[1..5]);
        Self { site, doc, features, attachment, kind, keep_score, finite_keep, roles }
    }

    fn action(&self, path: Path<'_>, replacement: &str) -> Features {
        let Some(subject) = path.subject else { return Features::new() };
        let mut features = self.controller(subject, path.support);
        let kind = self.kind;
        let value = path.support as u8;
        let margin = path.score(0) - self.keep_score;
        features.add(84, &[kind, margin.clamp(-16, 16) as i8 as u8]);
        features.add(85, &[value, self.finite_keep as u8, self.roles]);
        features.add(96, replacement.as_bytes());
        features.add(97, &[kind, self.roles, subject.relation as u8]);
        features
    }

    fn controller(&self, subject: AgreementController, support: i16) -> Features {
        let mut features = Features::new();
        let kind = self.kind;
        let words = &self.site.sentence.words;
        let at = self.site.at;
        let head = words.partition_point(|w| w.span.start < subject.span.start);
        let word = &words[head];
        let relation = subject.relation as u8;
        let distance = 12 + (head as isize - at as isize).clamp(-12, 12) as i8;
        let head_class = class(word);
        let left = head.checked_sub(1).map(|i| &words[i]);
        let right = words.get(head + 1).filter(|_| head + 1 != at);
        let start = head.min(at);
        let end = head.max(at);
        let mut between = 0;
        let mut words_between = 0;
        for i in start + 1..end.min(start + SUBJECT_WINDOW + 1) {
            let token = lower(&words[i]);
            between |= u8::from(preposition(token));
            between |= u8::from(relativizer(token)) << 1;
            between |= u8::from(determiner(token) != 0) << 2;
            between |= u8::from(auxiliary(token)) << 3;
            between |= u8::from(matches!(token, "and" | "or" | "but")) << 4;
            between |= u8::from(pronoun(token).is_some()) << 5;
            between |= u8::from(separator(self.doc, &words[i - 1], &words[i]) > 1) << 6;
            words_between += u8::from(tags(token) & FINITE != 0);
        }
        let head_gap = left.map_or_else(
            || separator_span(self.doc, Span::new(self.site.sentence.span.start, word.span.start)),
            |left| separator(self.doc, left, word),
        );
        let value = support as u8;
        let agreement = [subject.person as u8, subject.number as u8];
        features.add(80, &[kind, relation, value]);
        features.add(81, &[kind, distance as u8]);
        features.add(82, &[kind, head_class]);
        features.add(83, lower(word).as_bytes());
        features.add(86, &[kind, head_class, between]);
        features.add(87, &[kind, head_class, head_gap]);
        features.add(88, &[kind, between, relation]);
        features.add(89, &[kind, words_between.min(4)]);
        features.add(90, &[kind, agreement[0], agreement[1]]);
        features.add(91, &[head_class, left.map_or(0, class), right.map_or(0, class)]);
        features.add(92, &[kind, left.map_or(0, class), head_class]);
        features.add(93, &[kind, head_class, right.map_or(0, class)]);
        features.add(94, &[kind, value, u8::from(between != 0)]);
        features.add(95, &[kind, head_class, shape_of(self.doc, word)]);
        features.add(98, &[value, distance as u8, head_class]);
        features.add(99, &[left.map_or(0, class), head_gap]);
        features.add(100, &[kind, between, left.map_or(0, class)]);
        features.add(101, &[kind, head_class, distance as u8, left.map_or(0, class)]);
        if let Some(anchor) = left {
            features.add(102, lower(anchor).as_bytes());
        }
        features
    }
}

fn shape_of(doc: &Document, word: &Word) -> u8 {
    shape(doc.text(word.span))
}

fn shape(word: &str) -> u8 {
    let mut chars = word.chars();
    if !chars.next().is_some_and(char::is_uppercase) {
        0
    } else if chars.any(char::is_lowercase) {
        1
    } else {
        2
    }
}

fn separator(doc: &Document, left: &Word, right: &Word) -> u8 {
    separator_span(doc, Span::new(left.span.end, right.span.start))
}

fn separator_span(doc: &Document, span: Span) -> u8 {
    if span.len() > super::MAX_GAP {
        return 8;
    }
    let source = span.slice(&doc.prose);
    match source.trim() {
        "" if source.is_empty() => 0,
        "" => 1,
        "," => 2,
        ";" | ":" => 3,
        "(" | ")" | "[" | "]" => 4,
        "—" | "–" | "-" => 5,
        _ if source.bytes().any(|c| c.is_ascii_digit()) => 6,
        _ => 7,
    }
}

fn class(word: &Word) -> u8 {
    let word = lower(word);
    let flags = tags(word);
    match word {
        "and" | "or" | "but" => 1,
        "after" | "before" | "when" | "if" | "because" | "although" => 2,
        "to" => 3,
        "me" | "him" | "us" | "them" => 4,
        _ if relativizer(word) => 5,
        _ if pronoun(word).is_some() => 6,
        _ if determiner(word) != 0 => 7,
        _ if preposition(word) => 8,
        _ if verb_requires_base(word) => 9,
        _ if auxiliary(word) => 10,
        _ if flags & USUALLY_NOUN != 0 => 11,
        _ if flags & (SINGULAR | PLURAL | FINITE) == FINITE => 12,
        _ if flags & FINITE != 0 => 13,
        _ if flags & (SINGULAR | PLURAL) != 0 => 14,
        _ if flags & PARTICIPLE != 0 => 15,
        _ if flags & ADVERB != 0 => 16,
        _ if flags & ADJECTIVE != 0 => 17,
        _ => 18,
    }
}

#[cfg(test)]
mod training {
    use super::*;
    use crate::Format;
    use serde::Deserialize;
    use std::io::{BufRead, Write};

    #[derive(Deserialize)]
    struct Draft {
        id: String,
        text: String,
        source: String,
        edits: Vec<Reference>,
        attachments: Vec<Attachment>,
    }

    #[derive(Deserialize)]
    struct Attachment {
        start: usize,
        end: usize,
        controllers: Vec<usize>,
    }

    #[derive(Deserialize)]
    struct Reference {
        start: usize,
        end: usize,
        replacement: String,
        controllers: Vec<usize>,
    }

    #[test]
    #[ignore = "requires training documents prepared by contextual_repair/train.py"]
    fn export_repair_features() -> Result<(), Box<dyn std::error::Error>> {
        let directory = std::path::PathBuf::from(std::env::var("BLUEPENCIL_REPAIR_TRAINING")?);
        let input = std::io::BufReader::new(std::fs::File::open(directory.join("training.jsonl"))?);
        let mut output = std::io::BufWriter::new(std::fs::File::create(directory.join("features.tsv"))?);
        let mut role_output = std::io::BufWriter::new(std::fs::File::create(directory.join("attachments.tsv"))?);
        for line in input.lines() {
            let draft: Draft = serde_json::from_str(&line?)?;
            let doc = Document::mechanical("training", draft.text, Format::Plain);
            for p in &doc.paragraphs {
                for s in &p.sentences {
                    for (at, word) in s.words.iter().enumerate() {
                        let reference =
                            draft.edits.iter().find(|e| e.start == word.span.start && e.end == word.span.end);
                        let attachment =
                            draft.attachments.iter().find(|e| e.start == word.span.start && e.end == word.span.end);
                        if draft.source == "contrast" && reference.is_none() {
                            continue;
                        }
                        let Some(site) = Site::new(p, s, at) else { continue };
                        let mut lattice = site.lattice(&doc, p, false);
                        expand(&site, &doc, p, &mut lattice);
                        if lattice.saturated || lattice.paths().iter().all(|p| p.subject.is_none()) {
                            continue;
                        }
                        let context = Context::new(&site, &doc, &lattice);
                        for &path in lattice.paths() {
                            if let Some((fact, subject)) = attachment.zip(path.subject) {
                                let label = fact.controllers.contains(&subject.span.start);
                                write!(
                                    role_output,
                                    "{}\t{}\t{}\t{}\t{}",
                                    draft.id,
                                    draft.source,
                                    word.span.start,
                                    path.support,
                                    u8::from(label)
                                )?;
                                for index in context
                                    .attachment
                                    .values()
                                    .iter()
                                    .chain(context.controller(subject, path.support).values())
                                {
                                    write!(role_output, "\t{index}")?;
                                }
                                writeln!(role_output)?;
                            }
                            let Some((form, subject)) = path.replacement.zip(path.subject) else { continue };
                            let Some(replacement) = super::super::preserve_form(doc.text(word.span), lower(word), form)
                            else {
                                continue;
                            };
                            let label = reference.is_some_and(|edit| {
                                edit.replacement == replacement
                                    && (edit.controllers.is_empty() || edit.controllers.contains(&subject.span.start))
                            });
                            write!(
                                output,
                                "{}\t{}\t{}\t{}\t{}",
                                draft.id,
                                draft.source,
                                word.span.start,
                                path.support,
                                u8::from(label)
                            )?;
                            for index in context.features.values().iter().chain(context.action(path, form).values()) {
                                write!(output, "\t{index}")?;
                            }
                            writeln!(output)?;
                        }
                    }
                }
            }
        }
        output.flush()?;
        role_output.flush()?;
        Ok(())
    }
}
