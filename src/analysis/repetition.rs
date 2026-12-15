use std::collections::BTreeMap;
use std::collections::hash_map::{Entry, RandomState};
use std::hash::{BuildHasher, BuildHasherDefault, Hasher};
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::Arc;

use foldhash::HashMap;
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

/// Where a phrase starts: its paragraph, and its first word counted from the paragraph's first.
type Place = (u64, u32);

/// Every place a phrase starts, in order. Most phrases have one, so the entry is kept small.
enum Places {
    One(u64, u32),
    #[allow(clippy::box_collection)]
    Many(Box<Vec<Place>>),
}

impl Places {
    fn count(&self) -> usize {
        match self {
            Self::One(..) => 1,
            Self::Many(places) => places.len(),
        }
    }

    fn get(&self, at: usize) -> Place {
        match self {
            Self::One(owner, word) => (*owner, *word),
            Self::Many(places) => places[at],
        }
    }

    fn add(&mut self, place: Place) {
        match self {
            Self::One(owner, word) => {
                let mut places = vec![(*owner, *word), place];
                places.sort_unstable();
                *self = Self::Many(Box::new(places));
            }
            Self::Many(places) => {
                let at = if places.last() < Some(&place) {
                    places.len()
                } else {
                    places.partition_point(|other| *other < place)
                };
                places.insert(at, place);
            }
        }
    }

    /// Drops the places in a paragraph and returns how many are left.
    fn remove(&mut self, paragraph: u64) -> usize {
        match self {
            Self::One(owner, _) => usize::from(*owner != paragraph),
            Self::Many(places) => {
                let from = places.partition_point(|&(owner, _)| owner < paragraph);
                let to = places.partition_point(|&(owner, _)| owner <= paragraph);
                places.drain(from..to);
                let left = places.len();
                if let [(owner, word)] = places[..] {
                    *self = Self::One(owner, word);
                } else {
                    places.shrink_to(2 * left);
                }
                left
            }
        }
    }

    fn bytes(count: usize) -> usize {
        match count {
            0 => 0,
            1 => 32,
            _ => 56 + count * size_of::<Place>(),
        }
    }
}

/// The indexed words, each under a number that is free again once no paragraph uses the word.
#[derive(Default)]
struct Vocabulary {
    numbers: HashMap<Arc<String>, u32>,
    words: Vec<(Arc<String>, usize)>,
    free: Vec<u32>,
}

impl Vocabulary {
    fn add(&mut self, word: &Arc<String>) -> u32 {
        if let Some(&number) = self.numbers.get(word) {
            self.words[number as usize].1 += 1;
            return number;
        }
        let number = self.free.pop().unwrap_or(self.words.len() as u32);
        if number as usize == self.words.len() {
            self.words.push((word.clone(), 1));
        } else {
            self.words[number as usize] = (word.clone(), 1);
        }
        self.numbers.insert(word.clone(), number);
        number
    }

    fn remove(&mut self, number: u32) {
        let (word, uses) = &mut self.words[number as usize];
        *uses -= 1;
        if *uses == 0 {
            self.numbers.remove(word);
            *word = Arc::default();
            self.free.push(number);
        }
    }

    fn phrase(&self, words: &[u32]) -> String {
        words.iter().map(|&number| self.words[number as usize].0.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// A paragraph's words by number, which is all it takes to compare its phrases or to find them
/// again when it is removed.
#[derive(Default)]
struct Owner {
    words: Vec<u32>,
    /// Where each sentence read to its end stops in `words`.
    ends: Vec<u32>,
    sentence: usize,
    word: usize,
    complete: bool,
}

impl Owner {
    fn phrase(&self, start: u32, words: usize) -> &[u32] {
        &self.words[start as usize..][..words]
    }

    fn bytes(&self) -> usize {
        (self.words.capacity() + self.ends.capacity()) * size_of::<u32>()
    }
}

type Owners = HashMap<u64, Owner>;

/// The map's keys are fingerprints, which need no further hashing.
#[derive(Default)]
struct Fingerprint(u64);

impl Hasher for Fingerprint {
    fn write(&mut self, _: &[u8]) {
        unreachable!("fingerprints are hashed as one number")
    }
    fn write_u64(&mut self, fingerprint: u64) {
        self.0 = fingerprint;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// The phrases of one length. A phrase is in `clashes` when it arrived while another phrase held
/// its fingerprint, and in `groups` otherwise.
#[derive(Default)]
struct Level {
    groups: std::collections::HashMap<u64, Places, BuildHasherDefault<Fingerprint>>,
    clashes: HashMap<Box<[u32]>, Places>,
    /// Phrases with two places or more.
    candidates: BTreeMap<Arc<String>, Box<[u32]>>,
}

impl Level {
    fn holds(places: &Places, phrase: &[u32], owners: &Owners) -> bool {
        let (owner, start) = places.get(0);
        owners[&owner].phrase(start, phrase.len()) == phrase
    }

    fn places(&self, fingerprint: u64, phrase: &[u32], owners: &Owners) -> Option<&Places> {
        let group = self.groups.get(&fingerprint).filter(|places| Self::holds(places, phrase, owners));
        group.or_else(|| self.clashes.get(phrase))
    }

    /// Returns how many places the phrase now has.
    fn add(&mut self, fingerprint: u64, phrase: &[u32], place: Place, owners: &Owners) -> usize {
        let one = || Places::One(place.0, place.1);
        let places = match self.groups.entry(fingerprint) {
            Entry::Occupied(group) if Self::holds(group.get(), phrase, owners) => group.into_mut(),
            group => match (self.clashes.get_mut(phrase), group) {
                (Some(places), _) => places,
                (None, Entry::Vacant(group)) => {
                    group.insert(one());
                    return 1;
                }
                (None, Entry::Occupied(_)) => {
                    self.clashes.insert(phrase.into(), one());
                    return 1;
                }
            },
        };
        places.add(place);
        places.count()
    }

    /// Returns how many places the phrase had, and has left.
    fn remove(&mut self, fingerprint: u64, phrase: &[u32], paragraph: u64, owners: &Owners) -> (usize, usize) {
        let clash = !self.groups.get(&fingerprint).is_some_and(|places| Self::holds(places, phrase, owners));
        let places = if clash { self.clashes.get_mut(phrase) } else { self.groups.get_mut(&fingerprint) };
        let Some(places) = places else { return (0, 0) };
        let (had, left) = (places.count(), places.remove(paragraph));
        if left == 0 && clash {
            self.clashes.remove(phrase);
        } else if left == 0 {
            self.groups.remove(&fingerprint);
        }
        (had, left)
    }
}

/// Optional sentence-bounded n-gram occurrence index.
#[derive(Default)]
pub struct RepetitionIndex {
    min: usize,
    max: usize,
    /// Drawn at random, so that no text can be written to make its phrases clash.
    multiplier: u64,
    vocabulary: Vocabulary,
    /// By phrase length, from `min`.
    levels: Vec<Level>,
    owners: Owners,
    bytes: usize,
    changed_candidate: bool,
}

impl RepetitionIndex {
    pub fn new(min: usize, max: usize) -> Self {
        Self { min, max, multiplier: RandomState::new().hash_one(0) | 1, ..Default::default() }
    }
    pub fn bounds(&self) -> (usize, usize) {
        (self.min, self.max)
    }
    pub fn contains(&self, owner: u64) -> bool {
        self.owners.get(&owner).is_some_and(|state| state.complete)
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes + self.vocabulary.numbers.len() * 64
    }

    pub fn remove(&mut self, owner: u64) {
        self.remove_at_threshold(owner, usize::MAX);
    }

    pub(crate) fn remove_at_threshold(&mut self, owner: u64, min_count: usize) {
        let Some(state) = self.owners.get(&owner) else { return };
        let (mut from, partial) = (0, state.words.len() as u32);
        for &end in state.ends.iter().chain((state.word > 0).then_some(&partial)) {
            let words = &state.words[..end as usize];
            for start in from..end {
                phrases(&words[start as usize..], self.min, self.max, self.multiplier, |phrase, fingerprint| {
                    let level = &mut self.levels[phrase.len() - self.min.max(1)];
                    let (had, left) = level.remove(fingerprint, phrase, owner, &self.owners);
                    if had == left {
                        return;
                    }
                    self.changed_candidate |= had >= min_count;
                    self.bytes -= Places::bytes(had) - Places::bytes(left);
                    if had > 1 && left < 2 {
                        let phrase = self.vocabulary.phrase(phrase);
                        self.bytes -= candidate_bytes(&phrase);
                        level.candidates.remove(&phrase);
                    }
                });
            }
            from = end;
        }
        let state = self.owners.remove(&owner).expect("an indexed paragraph");
        self.bytes -= state.bytes() + 64;
        for number in state.words {
            self.vocabulary.remove(number);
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
        let id = paragraph.id;
        let owner = self.owners.entry(id).or_insert_with(|| {
            self.bytes += 64;
            Owner::default()
        });
        let before = owner.bytes();
        while budget > 0 && self.owners[&id].sentence < paragraph.sentences.len() {
            let owner = self.owners.get_mut(&id).expect("the paragraph being indexed");
            let words = &paragraph.sentences[owner.sentence].words;
            let base = owner.ends.last().map_or(0, |&end| end as usize);
            let starts = owner.word..words.len().min(owner.word.saturating_add(budget));
            budget -= starts.len().max(1);
            // The last phrases to start here end in words past it.
            let known = owner.words.len() - base;
            let read = words.len().min(starts.end.saturating_add(self.max));
            owner.words.extend(words[known..read].iter().map(|word| self.vocabulary.add(&word.lower)));
            if starts.end == words.len() {
                owner.ends.push(owner.words.len() as u32);
                owner.sentence += 1;
                owner.word = 0;
            } else {
                owner.word = starts.end;
            }
            let words = &self.owners[&id].words[base..];
            for start in starts {
                phrases(&words[start..], self.min, self.max, self.multiplier, |phrase, fingerprint| {
                    let length = phrase.len() - self.min.max(1);
                    if length >= self.levels.len() {
                        self.levels.resize_with(length + 1, Level::default);
                    }
                    let level = &mut self.levels[length];
                    let count = level.add(fingerprint, phrase, (id, (base + start) as u32), &self.owners);
                    self.bytes += Places::bytes(count) - Places::bytes(count - 1);
                    if count == 2 {
                        let text = self.vocabulary.phrase(phrase);
                        self.bytes += candidate_bytes(&text);
                        level.candidates.insert(Arc::new(text), phrase.into());
                    }
                    self.changed_candidate |= count >= min_count;
                });
            }
        }
        let owner = self.owners.get_mut(&id).expect("the paragraph being indexed");
        self.bytes += owner.bytes() - before;
        owner.complete = owner.sentence == paragraph.sentences.len();
        owner.complete
    }

    pub fn repeats(&self, doc: &Document, lex: &Lexicons, min_count: usize) -> Vec<Repeat> {
        select_repeats(self.min, self.max, min_count, lex, |n| {
            let level = self.level(n).into_iter();
            let groups = level.flat_map(|level| level.groups.values().chain(level.clashes.values()));
            let frequent = groups.filter(|places| places.count() >= min_count);
            frequent
                .map(|places| {
                    let (owner, start) = places.get(0);
                    let phrase = self.vocabulary.phrase(self.owners[&owner].phrase(start, n));
                    let mut spans: Vec<_> = (0..places.count()).map(|at| self.span(doc, places.get(at), n)).collect();
                    spans.sort_unstable();
                    (phrase, spans)
                })
                .collect()
        })
    }

    fn level(&self, words: usize) -> Option<&Level> {
        self.levels.get(words.checked_sub(self.min.max(1))?)
    }

    fn places(&self, phrase: &[u32]) -> &Places {
        let mut places = None;
        phrases(phrase, phrase.len(), phrase.len(), self.multiplier, |phrase, fingerprint| {
            places = self.level(phrase.len()).and_then(|level| level.places(fingerprint, phrase, &self.owners));
        });
        places.expect("an indexed phrase")
    }

    fn span(&self, doc: &Document, (owner, start): Place, words: usize) -> Span {
        let ends = &self.owners[&owner].ends;
        let sentence = ends.partition_point(|&end| end <= start);
        let first = start - if sentence == 0 { 0 } else { ends[sentence - 1] };
        let words = &doc.paragraphs[doc.paragraph_index(owner)].sentences[sentence].words[first as usize..][..words];
        Span::new(words[0].span.start, words[words.len() - 1].span.end)
    }
}

/// Visits the phrases of `min` to `max` words that `words` begins with, each with its fingerprint.
fn phrases(words: &[u32], min: usize, max: usize, multiplier: u64, mut visit: impl FnMut(&[u32], u64)) {
    let mut fingerprint = 0u64;
    for (last, &word) in words.iter().enumerate().take(max) {
        fingerprint = (fingerprint.rotate_left(23) ^ u64::from(word)).wrapping_mul(multiplier);
        if last + 1 >= min {
            visit(&words[..=last], fingerprint ^ fingerprint >> 32);
        }
    }
}

fn candidate_bytes(phrase: &str) -> usize {
    phrase.len() + 96
}

pub(crate) struct RepetitionScan {
    level: usize,
    after: Option<Arc<String>>,
    current: Option<Candidate>,
    covered: Coverage,
}

struct Candidate {
    phrase: Arc<String>,
    words: Box<[u32]>,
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
            let Some(candidate) = &mut self.current else {
                let next = index.level(self.level).and_then(|level| match &self.after {
                    Some(key) => level.candidates.range::<Arc<String>, _>((Excluded(key), Unbounded)).next(),
                    None => level.candidates.first_key_value(),
                });
                if let Some((phrase, words)) = next {
                    self.after = Some(phrase.clone());
                    if index.places(words).count() >= min_count
                        && phrase.split(' ').any(|word| !lex.stopwords.contains(word))
                    {
                        self.current = Some(Candidate {
                            phrase: phrase.clone(),
                            words: words.clone(),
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
            let places = index.places(&candidate.words);
            let span = index.span(doc, places.get(candidate.at), candidate.words.len());
            if candidate.emit {
                self.covered.add(span);
                emit(RepeatOccurrence { phrase: candidate.phrase.clone(), count: places.count(), span });
            } else if !self.covered.includes(span) {
                candidate.uncovered += 1;
                if candidate.uncovered == min_count {
                    candidate.emit = true;
                    candidate.at = 0;
                    continue;
                }
            }
            candidate.at += 1;
            if candidate.at == places.count() {
                self.current = None;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_survives_removals_and_clashing_fingerprints() {
        let text = "He walked to the old red barn. The old red barn. No no no no no.\n\n\
                    She saw the old red barn door, and he walked to the old red door.\n\n\
                    No no no. He walked to the old red barn.";
        let (doc, lex) = (Document::mechanical("t", text, crate::Format::Plain), Lexicons::default());
        let found = |repeats: Vec<Repeat>| repeats.into_iter().map(|r| (r.phrase, r.spans)).collect::<Vec<_>>();
        let expected = found(repeats(&doc, &lex, 2, 5, 2));
        assert!(expected.len() > 2, "{expected:?}");
        for clash in [false, true] {
            let mut index = RepetitionIndex::new(2, 5);
            if clash {
                index.multiplier = 0;
            }
            let insert =
                |index: &mut RepetitionIndex, at: usize| while !index.insert_chunk(&doc.paragraphs[at], 3, 2) {};
            (0..3).rev().for_each(|at| insert(&mut index, at));
            for at in [1, 0, 2] {
                index.remove(doc.paragraphs[at].id);
                index.insert_chunk(&doc.paragraphs[at], 4, 2);
                index.remove(doc.paragraphs[at].id);
                insert(&mut index, at);
                assert_eq!(found(index.repeats(&doc, &lex, 2)), expected);
            }
            assert_eq!(index.levels.iter().all(|level| level.clashes.is_empty()), !clash);
            doc.paragraphs.iter().for_each(|p| index.remove(p.id));
            assert_eq!(index.retained_bytes(), 0);
            assert!(index.levels.iter().all(|l| l.groups.len() + l.clashes.len() + l.candidates.len() == 0));
        }
    }
}
