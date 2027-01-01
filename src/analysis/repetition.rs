use std::collections::hash_map::{Entry, RandomState};
use std::collections::{BTreeMap, VecDeque};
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
use crate::text::{normalize, tokenize};

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Repeat {
    pub phrase: String,
    pub words: usize,
    pub count: usize,
    pub spans: Vec<Span>,
}

/// A frequent letter run within a Lens echo window, with original UTF-8 occurrences and context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LensEcho {
    pub word: String,
    pub spans: Vec<Span>,
    pub context: Span,
}

/// Lens echoes use 100-word windows at stride 50 plus an end-anchored window.
pub fn lens_echoes(doc: &Document) -> Vec<LensEcho> {
    const WINDOW: usize = 100;
    const STRIDE: usize = 50;
    const MAX_ECHOES: usize = 10;
    let mut found = Vec::new();
    let mut window = VecDeque::with_capacity(WINDOW);
    let mut count = 0usize;
    for span in tokenize::runs(&doc.prose, char::is_alphabetic) {
        if window.len() == WINDOW {
            window.pop_front();
        }
        window.push_back((span, normalize::visible(span.slice(&doc.prose)).to_lowercase()));
        count += 1;
        if count >= WINDOW && count.is_multiple_of(STRIDE) {
            collect_echoes(&window, &mut found, MAX_ECHOES);
            if found.len() == MAX_ECHOES {
                return found;
            }
        }
    }
    if count < WINDOW || !count.is_multiple_of(STRIDE) {
        collect_echoes(&window, &mut found, MAX_ECHOES);
    }
    found
}

fn collect_echoes(window: &VecDeque<(Span, String)>, found: &mut Vec<LensEcho>, limit: usize) {
    const COMMON: &[&str] = &[
        "their", "which", "would", "could", "should", "about", "there", "other", "after", "before", "these", "those",
        "where", "while", "being", "every", "never", "first", "great", "place", "point", "right", "small", "still",
        "think", "through", "under", "world",
    ];
    let mut frequencies: HashMap<&str, (usize, usize)> = HashMap::default();
    for (index, (_, word)) in window.iter().enumerate() {
        if word.chars().nth(4).is_some() && !COMMON.contains(&word.as_str()) {
            frequencies.entry(word).or_insert((0, index)).0 += 1;
        }
    }
    let mut candidates: Vec<_> = frequencies
        .into_iter()
        .filter(|&(word, (count, _))| count >= 3 && !found.iter().any(|echo| echo.word == word))
        .collect();
    candidates.sort_unstable_by_key(|&(word, (count, _))| (std::cmp::Reverse(count), word));
    for (word, (_, first)) in candidates.into_iter().take(limit - found.len()) {
        let spans = window.iter().filter_map(|(span, seen)| (seen == word).then_some(*span)).collect();
        let start = window[first.saturating_sub(5)].0.start;
        let end = window[(first + 5).min(window.len() - 1)].0.end;
        found.push(LensEcho { word: word.to_owned(), spans, context: Span::new(start, end) });
    }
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
    sort_repeats(&mut found);
    found
}

fn sort_repeats(found: &mut [Repeat]) {
    found.sort_by(|a, b| b.count.cmp(&a.count).then(b.words.cmp(&a.words)).then_with(|| a.phrase.cmp(&b.phrase)));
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

    /// Indexed phrases with at least `min_count` non-overlapping occurrences within `window` words.
    /// Each start uses its earliest non-overlapping successors. Spoken words still contribute to distance.
    pub fn nearby_repeats(
        &self,
        doc: &Document,
        lex: &Lexicons,
        min_count: usize,
        window: usize,
        include_dialogue: bool,
    ) -> Vec<Repeat> {
        if min_count < 2 || window == 0 {
            return Vec::new();
        }
        let mut before = 0;
        let bases: Vec<_> = doc
            .paragraphs
            .iter()
            .map(|p| {
                let base = before;
                before += p.word_count();
                base
            })
            .collect();
        let mut found = Vec::new();
        let mut covered = Coverage::default();
        for level in self.levels.iter().rev() {
            for (phrase, tokens) in &level.candidates {
                let words = tokens.len();
                if words > window / (min_count - 1) || phrase.split(' ').all(|word| lex.stopwords.contains(word)) {
                    continue;
                }
                let places = self.places(tokens);
                if places.count() < min_count {
                    continue;
                }
                let mut occurrences = Vec::new();
                for i in 0..places.count() {
                    let place = places.get(i);
                    let span = self.span(doc, place, words);
                    if covered.includes(span) || !include_dialogue && doc.overlaps_dialogue(span) {
                        continue;
                    }
                    occurrences.push((bases[doc.paragraph_index(place.0)] + place.1 as usize, span));
                }
                if occurrences.len() < min_count {
                    continue;
                }
                occurrences.sort_unstable();
                let spans = nearby_occurrences(&occurrences, words, min_count, window);
                if !spans.is_empty() {
                    for &span in &spans {
                        covered.add(span);
                    }
                    found.push(Repeat { phrase: phrase.as_str().to_owned(), words, count: spans.len(), spans });
                }
            }
        }
        sort_repeats(&mut found);
        found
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

fn nearby_occurrences(occurrences: &[(usize, Span)], words: usize, minimum: usize, window: usize) -> Vec<Span> {
    let n = occurrences.len();
    let mut next = vec![n; n + 1];
    let mut right = 0;
    for (i, &(start, _)) in occurrences.iter().enumerate() {
        while right < n && occurrences[right].0 < start + words {
            right += 1;
        }
        next[i] = right;
    }
    // Jump along earliest non-overlapping successors in O(n log minimum), even for large thresholds.
    let mut last: Vec<_> = (0..n).collect();
    let mut steps = minimum - 1;
    let mut jump = next.clone();
    while steps > 0 {
        if steps & 1 != 0 {
            for index in &mut last {
                *index = jump[*index];
            }
        }
        steps >>= 1;
        if steps > 0 {
            for i in 0..n {
                jump[i] = jump[jump[i]];
            }
        }
    }
    let mut spans = Vec::new();
    let mut remaining = vec![0; n];
    for (i, end) in last.into_iter().enumerate() {
        if end < n && occurrences[end].0 - occurrences[i].0 <= window {
            remaining[i] = minimum;
        }
        if remaining[i] != 0 {
            spans.push(occurrences[i].1);
            if remaining[i] > 1 {
                remaining[next[i]] = remaining[next[i]].max(remaining[i] - 1);
            }
        }
    }
    spans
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
    fn echo_windows_cover_the_tail_and_keep_original_offsets() {
        let text = format!(
            "{} The Lantern swayed, the lantern flickered, and the lantern died.",
            "about their place ".repeat(40)
        );
        let doc = Document::mechanical("test", text, crate::Format::Plain);
        let echoes = lens_echoes(&doc);
        assert_eq!(echoes.len(), 1);
        assert_eq!(echoes[0].word, "lantern");
        assert_eq!(echoes[0].spans.len(), 3);
        assert!(echoes[0].context.slice(&doc.prose).contains("Lantern swayed"));
        assert_eq!(echoes[0].spans[0].slice(&doc.prose), "Lantern");
    }

    #[test]
    fn echo_order_and_cap_are_deterministic() {
        let text = format!(
            "{}{}",
            "zebra ".repeat(5),
            "apple brick cedar dusty ember fjord glade hazel ivory jewel kayak ".repeat(3)
        );
        let doc = Document::mechanical("test", text, crate::Format::Plain);
        let echoes = lens_echoes(&doc);
        assert_eq!(echoes.len(), 10);
        assert_eq!(echoes[0].word, "zebra");
        assert_eq!(echoes[1].word, "apple");
        assert_eq!(echoes[9].word, "ivory");
    }

    #[test]
    fn nearby_phrases_use_inclusive_distance_and_cover_only_selected_occurrences() {
        let text = "Élodie saw the copper gate. Snow stung her eyes.\n\nThe Copper Gate held.\n\n\
                    A sparrow vanished behind the old ash tree. The copper gate was rusted.";
        let mut doc = Document::mechanical("test", text, crate::Format::Plain);
        let lex = Lexicons::default();
        let mut index = RepetitionIndex::new(3, 3);
        for p in doc.paragraphs.iter().rev() {
            index.insert(p);
        }
        for window in [6, 7, 8] {
            let found = index.nearby_repeats(&doc, &lex, 2, window, true);
            if window == 6 {
                assert!(found.is_empty());
            } else {
                assert_eq!(found.len(), 1);
                let spans: Vec<_> = found[0].spans.iter().map(|s| s.slice(text)).collect();
                assert_eq!(spans, ["the copper gate", "The Copper Gate"]);
            }
        }
        doc.dialogue = vec![doc.paragraphs[1].span];
        assert!(index.nearby_repeats(&doc, &lex, 2, 8, false).is_empty());
        assert_eq!(index.nearby_repeats(&doc, &lex, 2, 8, true)[0].count, 2);
    }

    #[test]
    fn near_short_phrases_survive_distant_longer_repeats() {
        let lex = Lexicons::default();
        let nearby = |text: &str, count, distance| {
            let doc = Document::mechanical("test", text, crate::Format::Plain);
            let mut index = RepetitionIndex::new(2, 3);
            for paragraph in &doc.paragraphs {
                index.insert(paragraph);
            }
            index.nearby_repeats(&doc, &lex, count, distance, true)
        };
        let text = "Copper gates rattled. Copper gates swung. Storm clouds gathered. Copper gates rattled.";
        let found = nearby(text, 2, 5);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].phrase.as_str(), found[0].count), ("copper gates", 2));
        assert!(nearby("Lantern lantern lantern.", 2, 10).is_empty());
        let text = "Copper latch snapped. An owl called. Copper latch failed. Dusk fell fast. Copper latch warped.";
        assert!(nearby(text, 3, 11).is_empty());
        assert_eq!(nearby(text, 3, 12)[0].count, 3);
    }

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
