use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::Lexicons;
use crate::span::Span;
use crate::stats::ngram;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Repeat {
    pub phrase: String,
    pub words: usize,
    pub count: usize,
    pub spans: Vec<Span>,
}

/// Repeated n-grams, skipping all-stopword phrases and shorter phrases that only occur
/// inside a longer repeat.
pub fn repeats(doc: &Document, lex: &Lexicons, min: usize, max: usize, min_count: usize) -> Vec<Repeat> {
    let max = max.min(doc.sentences().map(|s| s.words.len()).max().unwrap_or(0));
    if min == 0 || min > max {
        return Vec::new();
    }
    let mut levels = ngram::frequent(doc.sentences().map(|s| s.words.as_slice()), min, max, min_count);
    select_repeats(min, max, min_count, lex, |_| levels.pop().expect("one level per phrase length"))
}

fn select_repeats(
    min: usize,
    max: usize,
    min_count: usize,
    lex: &Lexicons,
    mut grams: impl FnMut(usize) -> Vec<(String, Vec<Span>)>,
) -> Vec<Repeat> {
    let mut found: Vec<Repeat> = Vec::new();
    let mut covered = Coverage::default();
    for n in (min..=max).rev() {
        let grams = grams(n);
        let mut level = Vec::new();
        for (phrase, spans) in grams {
            if spans.len() < min_count || phrase.split(' ').all(|w| lex.stopwords.contains(w)) {
                continue;
            }
            let fresh = spans.iter().filter(|s| !covered.includes(**s)).count();
            if fresh < min_count {
                continue;
            }
            level.push(Repeat { phrase, words: n, count: spans.len(), spans });
        }
        for span in level.iter().flat_map(|r| r.spans.iter().copied()) {
            covered.add(span);
        }
        found.extend(level);
    }
    found.sort_by(|a, b| b.count.cmp(&a.count).then(b.words.cmp(&a.words)).then_with(|| a.phrase.cmp(&b.phrase)));
    found
}

#[derive(Default)]
struct Coverage(BTreeMap<usize, usize>);

impl Coverage {
    fn includes(&self, span: Span) -> bool {
        self.0.range(..=span.start).next_back().is_some_and(|(_, &end)| end >= span.end)
    }

    fn add(&mut self, span: Span) {
        // Spans arrive longest-first, so a later one cannot enclose an earlier one.
        if !self.includes(span) {
            self.0.insert(span.start, span.end);
        }
    }
}

#[derive(Default)]
struct Owner {
    keys: Vec<(usize, Arc<String>)>,
    sentence: usize,
    word: usize,
    complete: bool,
}

enum OwnerSpans {
    One([Span; 1]),
    Many(Vec<Span>),
}

impl OwnerSpans {
    fn new(spans: Vec<Span>) -> Self {
        if spans.len() == 1 { Self::One([spans[0]]) } else { Self::Many(spans) }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::One(_) => 0,
            Self::Many(spans) => spans.capacity() * size_of::<Span>(),
        }
    }

    fn spans(&self) -> &[Span] {
        match self {
            Self::One(span) => span,
            Self::Many(spans) => spans,
        }
    }

    fn extend(&mut self, mut more: Vec<Span>) -> usize {
        let before = self.bytes();
        match self {
            Self::One([span]) => {
                more.insert(0, *span);
                *self = Self::Many(more);
            }
            Self::Many(spans) => spans.append(&mut more),
        }
        self.bytes() - before
    }
}

enum Postings {
    Single(u64, OwnerSpans),
    Shared(BTreeMap<u64, OwnerSpans>),
}

impl Postings {
    fn add(&mut self, id: u64, spans: Vec<Span>) -> (bool, usize) {
        match self {
            Self::Single(owner, stored) if *owner == id => (false, stored.extend(spans)),
            Self::Single(owner, stored) => {
                let spans = OwnerSpans::new(spans);
                let bytes = spans.bytes() + 96;
                let existing = std::mem::replace(stored, OwnerSpans::Many(Vec::new()));
                *self = Self::Shared(BTreeMap::from([(*owner, existing), (id, spans)]));
                (true, bytes)
            }
            Self::Shared(owners) => match owners.entry(id) {
                std::collections::btree_map::Entry::Occupied(entry) => (false, entry.into_mut().extend(spans)),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let spans = OwnerSpans::new(spans);
                    let bytes = spans.bytes() + 64;
                    entry.insert(spans);
                    (true, bytes)
                }
            },
        }
    }

    fn first(&self) -> (u64, &[Span]) {
        match self {
            Self::Single(owner, spans) => (*owner, spans.spans()),
            Self::Shared(owners) => {
                let (&owner, spans) = owners.first_key_value().expect("nonempty occurrence group");
                (owner, spans.spans())
            }
        }
    }

    fn next(&self, owner: u64) -> Option<(u64, &[Span])> {
        match self {
            Self::Single(..) => None,
            Self::Shared(owners) => {
                owners.range((Excluded(owner), Unbounded)).next().map(|(&owner, spans)| (owner, spans.spans()))
            }
        }
    }

    fn spans(&self, owner: u64) -> &[Span] {
        match self {
            Self::Single(_, spans) => spans.spans(),
            Self::Shared(owners) => owners[&owner].spans(),
        }
    }
}

struct Group {
    count: usize,
    postings: Postings,
}

#[derive(Default)]
struct Level {
    groups: HashMap<Arc<String>, Group>,
    candidates: BTreeSet<Arc<String>>,
}

/// Optional sentence-bounded n-gram occurrence index. Offsets are paragraph-relative.
#[derive(Default)]
pub struct RepetitionIndex {
    min: usize,
    max: usize,
    levels: BTreeMap<usize, Level>,
    owners: HashMap<u64, Owner>,
    bytes: usize,
    changed_candidate: bool,
}

impl RepetitionIndex {
    pub fn new(min: usize, max: usize) -> Self {
        Self { min, max, ..Default::default() }
    }
    pub fn bounds(&self) -> (usize, usize) {
        (self.min, self.max)
    }
    pub fn contains(&self, owner: u64) -> bool {
        self.owners.get(&owner).is_some_and(|state| state.complete)
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes
    }

    pub fn remove(&mut self, owner: u64) {
        self.remove_at_threshold(owner, usize::MAX);
    }

    pub(crate) fn remove_at_threshold(&mut self, owner: u64, min_count: usize) {
        let Some(state) = self.owners.remove(&owner) else { return };
        self.bytes -= state.keys.capacity() * size_of::<(usize, Arc<String>)>() + 64;
        for (n, key) in state.keys {
            let level = self.levels.get_mut(&n).expect("indexed n-gram level");
            let group = level.groups.get_mut(&key).expect("indexed n-gram group");
            self.changed_candidate |= group.count >= min_count;
            let (count, bytes) = match &mut group.postings {
                Postings::Single(_, spans) => (spans.spans().len(), spans.bytes()),
                Postings::Shared(owners) => {
                    let spans = owners.remove(&owner).expect("indexed n-gram owner");
                    if owners.len() == 1 {
                        let (remaining, rest) = owners.pop_first().expect("remaining n-gram owner");
                        group.postings = Postings::Single(remaining, rest);
                        (spans.spans().len(), spans.bytes() + 96)
                    } else {
                        (spans.spans().len(), spans.bytes() + 64)
                    }
                }
            };
            group.count -= count;
            self.bytes -= bytes;
            if group.count < 2 && level.candidates.remove(&key) {
                self.bytes -= 32;
            }
            if group.count == 0 {
                self.bytes -= key.capacity() + 112;
                level.groups.remove(&key);
            }
        }
    }

    pub fn insert(&mut self, paragraph: &crate::Paragraph) {
        self.insert_chunk(paragraph, usize::MAX, usize::MAX);
    }

    pub(crate) fn reset_candidate_changes(&mut self) {
        self.changed_candidate = false;
    }

    pub(crate) fn changed_candidate(&self) -> bool {
        self.changed_candidate
    }

    pub(crate) fn insert_chunk(&mut self, paragraph: &crate::Paragraph, mut budget: usize, min_count: usize) -> bool {
        let owner = self.owners.entry(paragraph.id).or_insert_with(|| {
            self.bytes += 64;
            Owner::default()
        });
        if owner.complete {
            return true;
        }
        let mut segments = Vec::new();
        while budget > 0 && owner.sentence < paragraph.sentences.len() {
            let words = &paragraph.sentences[owner.sentence].words[owner.word..];
            let starts = words.len().min(budget);
            segments.push((words, starts));
            budget -= starts.max(1);
            if starts == words.len() {
                owner.sentence += 1;
                owner.word = 0;
            } else {
                owner.word += starts;
            }
        }
        let before = owner.keys.capacity();
        for n in self.min..=self.max {
            if n == 0 {
                continue;
            }
            let level = self.levels.entry(n).or_default();
            let sentences = segments.iter().map(|&(words, starts)| &words[..words.len().min(starts + n - 1)]);
            for (phrase, mut spans) in ngram::collect(sentences, n) {
                for span in &mut spans {
                    span.start -= paragraph.span.start;
                    span.end -= paragraph.span.start;
                }
                let count = spans.len();
                let (key, group) = if let Some((key, _)) = level.groups.get_key_value(&phrase) {
                    let key = key.clone();
                    let group = level.groups.get_mut(&key).expect("existing exact n-gram");
                    let (new_owner, bytes) = group.postings.add(paragraph.id, spans);
                    self.bytes += bytes;
                    if new_owner {
                        owner.keys.push((n, key.clone()));
                    }
                    group.count += count;
                    (key, group)
                } else {
                    let key = Arc::new(phrase);
                    let spans = OwnerSpans::new(spans);
                    self.bytes += key.capacity() + 112 + spans.bytes();
                    let group = Group { count, postings: Postings::Single(paragraph.id, spans) };
                    level.groups.insert(key.clone(), group);
                    owner.keys.push((n, key.clone()));
                    let group = level.groups.get_mut(&key).expect("inserted n-gram");
                    (key, group)
                };
                if group.count >= 2 && level.candidates.insert(key) {
                    self.bytes += 32;
                }
                self.changed_candidate |= group.count >= min_count;
            }
        }
        self.bytes += (owner.keys.capacity() - before) * size_of::<(usize, Arc<String>)>();
        owner.complete = owner.sentence == paragraph.sentences.len();
        owner.complete
    }

    pub fn repeats(&self, doc: &Document, lex: &Lexicons, min_count: usize) -> Vec<Repeat> {
        select_repeats(self.min, self.max, min_count, lex, |n| {
            self.levels
                .get(&n)
                .into_iter()
                .flat_map(|level| &level.groups)
                .filter_map(|(phrase, group)| {
                    if group.count < min_count {
                        return None;
                    }
                    let mut spans = Vec::with_capacity(group.count);
                    let mut posting = Some(group.postings.first());
                    while let Some((owner, local)) = posting {
                        let origin = doc.paragraph_origin(owner);
                        spans.extend(local.iter().map(|s| Span::new(origin + s.start, origin + s.end)));
                        posting = group.postings.next(owner);
                    }
                    spans.sort_unstable();
                    Some((phrase.as_str().to_owned(), spans))
                })
                .collect()
        })
    }
}

pub(crate) struct RepetitionScan {
    level: usize,
    after: Option<Arc<String>>,
    current: Option<Candidate>,
    covered: Coverage,
}

struct Candidate {
    phrase: Arc<String>,
    owner: u64,
    at: usize,
    uncovered: usize,
    emit: bool,
}

pub(crate) struct RepeatOccurrence {
    pub phrase: Arc<String>,
    pub count: usize,
    pub span: Span,
}

impl RepetitionScan {
    pub(crate) fn new(index: &RepetitionIndex) -> Self {
        Self { level: index.max, after: None, current: None, covered: Coverage::default() }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.covered.0.len() * 32
    }

    pub(crate) fn advance(
        &mut self,
        index: &RepetitionIndex,
        doc: &Document,
        lex: &Lexicons,
        min_count: usize,
        budget: usize,
        mut emit: impl FnMut(RepeatOccurrence),
    ) -> bool {
        for _ in 0..budget {
            if self.level < index.min {
                return true;
            }
            let level = index.levels.get(&self.level);
            let Some(candidate) = &mut self.current else {
                let next = level.and_then(|level| match &self.after {
                    Some(key) => level.candidates.range::<Arc<String>, _>((Excluded(key), Unbounded)).next(),
                    None => level.candidates.first(),
                });
                if let Some(key) = next {
                    self.after = Some(key.clone());
                    let group = &level.expect("n-gram level").groups[key];
                    if group.count >= min_count && key.split(' ').any(|word| !lex.stopwords.contains(word)) {
                        self.current = Some(Candidate {
                            phrase: key.clone(),
                            owner: group.postings.first().0,
                            at: 0,
                            uncovered: 0,
                            emit: false,
                        });
                    }
                } else {
                    if self.level == index.min {
                        return true;
                    }
                    self.level -= 1;
                    self.after = None;
                }
                continue;
            };
            let group = &level.expect("n-gram level").groups[&candidate.phrase];
            let origin = doc.paragraph_origin(candidate.owner);
            let local = group.postings.spans(candidate.owner)[candidate.at];
            let span = Span::new(origin + local.start, origin + local.end);
            if candidate.emit {
                self.covered.add(span);
                emit(RepeatOccurrence { phrase: candidate.phrase.clone(), count: group.count, span });
            } else if !self.covered.includes(span) {
                candidate.uncovered += 1;
                if candidate.uncovered == min_count {
                    candidate.emit = true;
                    candidate.owner = group.postings.first().0;
                    candidate.at = 0;
                    continue;
                }
            }
            candidate.at += 1;
            if candidate.at == group.postings.spans(candidate.owner).len() {
                if let Some((owner, _)) = group.postings.next(candidate.owner) {
                    candidate.owner = owner;
                    candidate.at = 0;
                } else {
                    self.current = None;
                }
            }
        }
        false
    }
}
