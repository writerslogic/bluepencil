use std::collections::hash_map::{Entry, RandomState};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{BuildHasher, BuildHasherDefault, Hasher};
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::Arc;

use foldhash::HashMap;
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::{Document, Token, Tokens};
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
    let mut levels = ngram::frequent_in(doc, min, max, min_count);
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
    Many(Box<VecDeque<Place>>),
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
                let first = (*owner, *word);
                *self = Self::Many(Box::new(VecDeque::from([first.min(place), first.max(place)])));
            }
            Self::Many(places) => {
                if places.back() < Some(&place) {
                    places.push_back(place);
                } else {
                    let at = places.partition_point(|other| *other < place);
                    places.insert(at, place);
                }
            }
        }
    }

    /// Drops the places in a paragraph and returns how many are left.
    fn remove(&mut self, paragraph: u64) -> usize {
        match self {
            Self::One(owner, _) => usize::from(*owner != paragraph),
            Self::Many(places) => {
                if paragraph < places[0].0 || paragraph > places[places.len() - 1].0 {
                    return places.len();
                }
                let from = places.partition_point(|&(owner, _)| owner < paragraph);
                if places[from].0 != paragraph {
                    return places.len();
                }
                let to = places.partition_point(|&(owner, _)| owner <= paragraph);
                places.drain(from..to);
                let left = places.len();
                if left == 1 {
                    let (owner, word) = places[0];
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
            _ => 32 + size_of::<VecDeque<Place>>() + (count + 1) * size_of::<Place>(),
        }
    }
}

/// Removal needs the original symbols even after the document has dropped this paragraph.
struct Owner {
    tokens: Arc<Tokens>,
    sentence: usize,
    word: usize,
}

impl Owner {
    fn phrase(&self, start: u32, words: usize) -> &[Token] {
        &self.tokens.words[start as usize..][..words]
    }

    fn suffix(&self, start: u32) -> &[Token] {
        let sentence = self.tokens.sentences.partition_point(|s| s.end <= start);
        let end = self.tokens.sentences[sentence].end;
        &self.tokens.words[start as usize..end as usize]
    }

    fn complete(&self) -> bool {
        self.sentence == self.tokens.sentences.len()
    }
}

type Owners = HashMap<u64, Owner>;

fn phrase_text(doc: &Document, tokens: &[Token]) -> String {
    ngram::phrase(tokens.iter().map(|t| doc.lower(t.sym)))
}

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
    clashes: HashMap<u64, Vec<Places>>,
    /// The first place of each phrase with two places or more.
    candidates: BTreeSet<Place>,
}

#[derive(Clone, Copy)]
enum Update {
    Insert,
    Remove,
}

impl Level {
    fn all(&self) -> impl Iterator<Item = &Places> {
        self.groups.values().chain(self.clashes.values().flatten())
    }

    fn holds(places: &Places, phrase: &[Token], owners: &Owners) -> bool {
        let (owner, start) = places.get(0);
        owners[&owner].phrase(start, phrase.len()).iter().zip(phrase).all(|(a, b)| a.sym == b.sym)
    }

    fn places(&self, fingerprint: u64, phrase: &[Token], owners: &Owners) -> Option<&Places> {
        let group = self.groups.get(&fingerprint).filter(|places| Self::holds(places, phrase, owners));
        group.or_else(|| self.clashes.get(&fingerprint)?.iter().find(|p| Self::holds(p, phrase, owners)))
    }

    /// Returns counts before and after, and the original place on promotion.
    fn add(
        &mut self,
        fingerprint: u64,
        phrase: &[Token],
        place: Place,
        owners: &Owners,
    ) -> (usize, usize, Option<Place>) {
        let one = || Places::One(place.0, place.1);
        let places = match self.groups.entry(fingerprint) {
            Entry::Occupied(group) if Self::holds(group.get(), phrase, owners) => group.into_mut(),
            group => {
                let clash = self
                    .clashes
                    .get_mut(&fingerprint)
                    .and_then(|others| others.iter_mut().find(|p| Self::holds(p, phrase, owners)));
                if let Some(places) = clash {
                    places
                } else {
                    if let Entry::Vacant(group) = group {
                        group.insert(one());
                    } else {
                        self.clashes.entry(fingerprint).or_default().push(one());
                    }
                    return (0, 1, None);
                }
            }
        };
        let had = places.count();
        let first = places.get(0);
        places.add(place);
        if had == 1 || place < first {
            if had > 1 {
                self.candidates.remove(&first);
            }
            self.candidates.insert(places.get(0));
        }
        (had, had + 1, (had == 1).then_some(first))
    }

    /// Returns counts before and after, and the surviving place on demotion.
    fn remove(
        &mut self,
        fingerprint: u64,
        phrase: &[Token],
        paragraph: u64,
        owners: &Owners,
    ) -> (usize, usize, Option<Place>) {
        let mut clash = None;
        let places = if let Some(group) = self.groups.get_mut(&fingerprint).filter(|p| Self::holds(p, phrase, owners)) {
            group
        } else {
            let Some(others) = self.clashes.get_mut(&fingerprint) else { return (0, 0, None) };
            let Some(at) = others.iter().position(|p| Self::holds(p, phrase, owners)) else { return (0, 0, None) };
            clash = Some(at);
            &mut others[at]
        };
        let first = places.get(0);
        let (had, left) = (places.count(), places.remove(paragraph));
        if had > 1 && (left < 2 || places.get(0) != first) {
            self.candidates.remove(&first);
            if left > 1 {
                self.candidates.insert(places.get(0));
            }
        }
        let last = (had > 1 && left == 1).then(|| places.get(0));
        if left == 0 {
            if let Some(at) = clash {
                let others = self.clashes.get_mut(&fingerprint).expect("an indexed collision");
                others.swap_remove(at);
                if others.is_empty() {
                    self.clashes.remove(&fingerprint);
                }
            } else {
                self.groups.remove(&fingerprint);
            }
        }
        (had, left, last)
    }
}

/// Optional sentence-bounded n-gram occurrence index.
#[derive(Default)]
pub struct RepetitionIndex {
    min: usize,
    max: usize,
    /// Drawn at random, so that no text can be written to make its phrases clash.
    multiplier: u64,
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
        self.owners.get(&owner).is_some_and(Owner::complete)
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes + self.owners.len() * (size_of::<(u64, Owner)>() + 1)
    }

    pub fn remove(&mut self, owner: u64) {
        self.remove_at_threshold(owner, usize::MAX);
    }

    pub(crate) fn remove_at_threshold(&mut self, owner: u64, min_count: usize) {
        let Some(state) = self.owners.get(&owner) else { return };
        let through = state.word;
        for i in 0..state.tokens.sentences.len() {
            let boundary = self.owners[&owner].tokens.sentences[i];
            let (first, end) = (boundary.first as usize, boundary.end as usize);
            if first >= through {
                break;
            }
            self.update(owner, first..end.min(through), end, min_count, Update::Remove);
        }
        self.owners.remove(&owner);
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
        let owner = self.owners.entry(id).or_insert_with(|| Owner {
            tokens: Arc::clone(&paragraph.tokens),
            sentence: 0,
            word: 0,
        });
        let (mut sentence, mut word) = (owner.sentence, owner.word);
        while budget > 0 && sentence < paragraph.sentence_count() {
            let end = paragraph.tokens.sentences[sentence].end as usize;
            let through = end.min(word.saturating_add(budget));
            budget -= (through - word).max(1);
            self.update(id, word..through, end, min_count, Update::Insert);
            word = through;
            sentence += usize::from(word == end);
        }
        let owner = self.owners.get_mut(&id).expect("the paragraph being indexed");
        owner.sentence = sentence;
        owner.word = word;
        owner.complete()
    }

    fn update(&mut self, owner: u64, starts: std::ops::Range<usize>, end: usize, min_count: usize, update: Update) {
        let min = self.min;
        if min == 0 || min > self.max {
            return;
        }
        let mut record = |place: Place, (phrase, fingerprint): (&[Token], u64)| {
            let length = phrase.len() - min;
            if length >= self.levels.len() {
                if matches!(update, Update::Remove) {
                    return (0, 0, None);
                }
                self.levels.resize_with(length + 1, Level::default);
            }
            let level = &mut self.levels[length];
            let (had, left, other) = match update {
                Update::Insert => level.add(fingerprint, phrase, place, &self.owners),
                Update::Remove => level.remove(fingerprint, phrase, place.0, &self.owners),
            };
            if had != left {
                self.changed_candidate |= had.max(left) >= min_count;
                self.bytes = self.bytes - Places::bytes(had) + Places::bytes(left);
            }
            (had, left, other)
        };
        let words = &self.owners[&owner].tokens.words[..end];
        for start in starts {
            let place = (owner, start as u32);
            let mut grams = phrases(&words[start..], min, self.max, self.multiplier);
            let Some(prefix) = grams.next() else { break };
            let (had, left, other) = record(place, prefix);
            if min == self.max || matches!((had, left), (0, 1) | (1, 0)) {
                continue;
            }
            // One prefix removal drops all its starts in this paragraph, but each start
            // may have a different extension. Visit those even if the prefix is gone.
            for gram in grams {
                record(place, gram);
            }
            if let Some(other) = other {
                let suffix = self.owners[&other.0].suffix(other.1);
                for gram in phrases(suffix, min + 1, self.max, self.multiplier) {
                    record(other, gram);
                }
            }
        }
    }

    pub fn repeats(&self, doc: &Document, lex: &Lexicons, min_count: usize) -> Vec<Repeat> {
        if self.min == 0 || self.levels.is_empty() {
            return Vec::new();
        }
        let max = if min_count < 2 {
            self.max.min(doc.sentences().map(|s| s.words.len()).max().unwrap_or(0))
        } else {
            self.min + self.levels.len() - 1
        };
        select_repeats(self.min, max, min_count, lex, |n| {
            let groups = self.level(n).into_iter().flat_map(Level::all);
            let frequent = groups.filter(|places| places.count() >= min_count);
            let mut matches: Vec<_> = frequent
                .map(|places| {
                    let (owner, start) = places.get(0);
                    let phrase = phrase_text(doc, self.owners[&owner].phrase(start, n));
                    let mut spans: Vec<_> = (0..places.count()).map(|at| phrase_span(doc, places.get(at), n)).collect();
                    spans.sort_unstable();
                    (phrase, spans)
                })
                .collect();
            // The public query also accepts a threshold of one. Restore the extensions
            // omitted from the index only for that request, including on a partial index.
            if min_count < 2 && n > self.min {
                for places in self.levels[0].all().filter(|p| p.count() == 1) {
                    let place = places.get(0);
                    if let Some(phrase) = self.owners[&place.0].suffix(place.1).get(..n) {
                        matches.push((phrase_text(doc, phrase), vec![phrase_span(doc, place, n)]));
                    }
                }
            }
            matches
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
        for (offset, level) in self.levels.iter().enumerate().rev() {
            let words = self.min + offset;
            if words > window / (min_count - 1) {
                continue;
            }
            for &first in &level.candidates {
                let (tokens, places) = self.candidate(first, words).expect("an indexed candidate");
                if places.count() < min_count || tokens.iter().all(|t| lex.stopwords.contains(doc.lower(t.sym))) {
                    continue;
                }
                let mut occurrences = Vec::new();
                for i in 0..places.count() {
                    let place = places.get(i);
                    let span = phrase_span(doc, place, words);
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
                    found.push(Repeat { phrase: phrase_text(doc, tokens), words, count: spans.len(), spans });
                }
            }
        }
        sort_repeats(&mut found);
        found
    }

    fn level(&self, words: usize) -> Option<&Level> {
        self.levels.get(words.checked_sub(self.min.max(1))?)
    }

    fn candidate(&self, first: Place, n: usize) -> Option<(&[Token], &Places)> {
        let phrase = self.owners.get(&first.0)?.phrase(first.1, n);
        let (_, fingerprint) = phrases(phrase, n, n, self.multiplier).next().expect("a nonempty phrase");
        let places = self.level(n)?.places(fingerprint, phrase, &self.owners)?;
        (places.count() >= 2 && places.get(0) == first).then_some((phrase, places))
    }
}

fn phrase_span(doc: &Document, (owner, start): Place, words: usize) -> Span {
    let paragraph = &doc.paragraphs[doc.paragraph_index(owner)];
    let start = start as usize;
    Span::new(paragraph.word_span(start).start, paragraph.word_span(start + words - 1).end)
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
fn phrases(words: &[Token], min: usize, max: usize, multiplier: u64) -> impl Iterator<Item = (&[Token], u64)> {
    words
        .iter()
        .enumerate()
        .take(max)
        .scan(0u64, move |hash, (last, word)| {
            *hash = (hash.rotate_left(23) ^ u64::from(word.sym)).wrapping_mul(multiplier);
            Some((&words[..=last], *hash ^ *hash >> 32))
        })
        .skip(min - 1)
}

pub(crate) struct RepetitionScan {
    level: usize,
    after: Option<Place>,
    current: Option<Candidate>,
    covered: Coverage,
}

struct Candidate {
    phrase: Option<Arc<String>>,
    at: usize,
    uncovered: usize,
}

pub(crate) struct RepeatOccurrence {
    pub phrase: Arc<String>,
    pub count: usize,
    pub owner: u64,
    pub span: Span,
}

impl RepetitionScan {
    pub(crate) fn new(index: &RepetitionIndex) -> Self {
        Self { level: index.max, after: None, current: None, covered: Coverage::default() }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.covered.0.len() * 32
            + self
                .current
                .as_ref()
                .filter(|c| c.at == 0)
                .and_then(|c| c.phrase.as_ref())
                .map_or(0, |p| p.capacity() + size_of::<String>() + 2 * size_of::<usize>())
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
                let next = index.level(self.level).and_then(|level| match self.after {
                    Some(key) => level.candidates.range((Excluded(key), Unbounded)).next(),
                    None => level.candidates.first(),
                });
                if let Some(&first) = next {
                    self.after = Some(first);
                    let (words, places) = index.candidate(first, self.level).expect("an indexed candidate");
                    if places.count() >= min_count && words.iter().any(|t| !lex.stopwords.contains(doc.lower(t.sym))) {
                        self.current = Some(Candidate { phrase: None, at: 0, uncovered: 0 });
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
            let first = self.after.expect("the active candidate");
            let Some((words, places)) = index.candidate(first, self.level) else {
                self.current = None;
                continue;
            };
            if candidate.at >= places.count() || places.count() < min_count {
                self.current = None;
                continue;
            }
            let place = places.get(candidate.at);
            let span = phrase_span(doc, place, self.level);
            if let Some(phrase) = &candidate.phrase {
                self.covered.add(span);
                emit(RepeatOccurrence { phrase: phrase.clone(), count: places.count(), owner: place.0, span });
            } else if !self.covered.includes(span) {
                candidate.uncovered += 1;
                if candidate.uncovered == min_count {
                    candidate.phrase = Some(Arc::new(phrase_text(doc, words)));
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
    fn unique_prefixes_cost_only_the_minimum_level() {
        let text = "Copper leaves trembled beneath a brilliant moon. Winter winds crossed the river.";
        let doc = Document::mechanical("t", text, crate::Format::Plain);
        let mut minimum = RepetitionIndex::new(4, 4);
        let mut extended = RepetitionIndex::new(4, 6);
        for p in &doc.paragraphs {
            minimum.insert(p);
            extended.insert(p);
        }
        assert_eq!(extended.levels.len(), 1);
        assert_eq!(extended.retained_bytes(), minimum.retained_bytes());
        let lex = Lexicons::default();
        let spans = |list: Vec<Repeat>| list.into_iter().map(|r| (r.phrase, r.spans)).collect::<Vec<_>>();
        assert_eq!(spans(extended.repeats(&doc, &lex, 1)), spans(repeats(&doc, &lex, 4, 6, 1)));
        assert!(extended.repeats(&doc, &lex, 2).is_empty());
    }

    #[test]
    fn promotions_stop_at_sentence_ends_and_demote_after_partial_removal() {
        let text = "Copper gate. Winter returned.\n\nCopper gate winter returned.";
        let doc = Document::mechanical("t", text, crate::Format::Plain);
        let mut index = RepetitionIndex::new(2, 4);
        let (short, long) = (&doc.paragraphs[0], &doc.paragraphs[1]);
        index.insert(short);
        let before = index.retained_bytes();
        assert!(!index.insert_chunk(long, 1, 3));
        assert!(!index.changed_candidate());
        assert_eq!(index.levels.len(), 3);
        for level in &index.levels[1..] {
            assert_eq!(level.all().map(Places::count).collect::<Vec<_>>(), [1]);
            assert!(level.candidates.is_empty());
        }
        index.remove_at_threshold(long.id, 3);
        assert!(!index.changed_candidate());
        assert_eq!(index.retained_bytes(), before);
        assert!(index.levels[1..].iter().all(|l| l.all().next().is_none()));
        index.insert(long);
        assert!(index.levels[1..].iter().all(|l| l.candidates.is_empty()));
    }

    #[test]
    fn a_partial_owner_can_be_promoted_demoted_and_promoted_again() {
        let text = "Copper gate held firm. End.\n\nCopper gate held firm. Copper gate swung open.";
        let doc = Document::mechanical("t", text, crate::Format::Plain);
        let (first, second) = (&doc.paragraphs[0], &doc.paragraphs[1]);
        let lex = Lexicons::default();
        let mut index = RepetitionIndex::new(2, 4);
        index.multiplier = 0;
        assert!(!index.insert_chunk(first, 1, 3));
        let before = index.retained_bytes();
        while !index.insert_chunk(second, 1, 3) {}
        assert!(index.changed_candidate());
        assert_eq!(index.levels[2].candidates.len(), 1);
        index.reset_candidate_changes();
        index.remove_at_threshold(second.id, 3);
        assert!(index.changed_candidate());
        assert_eq!(index.retained_bytes(), before);
        assert!(index.levels[1..].iter().all(|l| l.all().next().is_none() && l.candidates.is_empty()));
        index.reset_candidate_changes();
        assert!(!index.insert_chunk(second, 1, 2));
        assert!(index.changed_candidate());
        for p in &doc.paragraphs {
            index.insert(p);
        }
        let near = index.nearby_repeats(&doc, &lex, 2, 5, true);
        assert_eq!(near.len(), 1);
        assert_eq!((near[0].phrase.as_str(), near[0].count), ("copper gate held firm", 2));
        let mut scan = RepetitionScan::new(&index);
        let mut places = Vec::new();
        while !scan.advance(&index, &doc, &lex, 2, 1, |occurrence| {
            places.push((occurrence.owner, occurrence.span));
        }) {}
        assert_eq!(places, [(first.id, near[0].spans[0]), (second.id, near[0].spans[1])]);
    }

    #[test]
    fn chunked_promotions_match_batch_across_bounds_and_thresholds() {
        let text = "Élodie saw the gate. The gate stood open.\n\nÉlodie saw the gate again.\n\n\
                    The gate stood open. Élodie saw the gate. Night night night night.";
        let doc = Document::mechanical("t", text, crate::Format::Plain);
        let lex = Lexicons::shared();
        let summary =
            |list: Vec<Repeat>| list.into_iter().map(|r| (r.phrase, r.words, r.count, r.spans)).collect::<Vec<_>>();
        for (min, max) in [(1, 1), (1, 4), (2, 5), (4, 6), (5, 32)] {
            let mut index = RepetitionIndex::new(min, max);
            for p in doc.paragraphs.iter().rev() {
                while !index.insert_chunk(p, 1, 2) {}
            }
            for count in [1, 2, 3, 4] {
                assert_eq!(
                    summary(index.repeats(&doc, &lex, count)),
                    summary(repeats(&doc, &lex, min, max, count)),
                    "{min}..={max}, count={count}"
                );
            }
        }
    }

    #[test]
    fn removing_the_representative_mid_scan_rebases_surviving_places() {
        let text = "Dawn copper gate rests.\n\nNoon copper gate rests.\n\nDusk copper gate rests.";
        let mut doc = Document::mechanical("t", text, crate::Format::Plain);
        let lex = Lexicons::shared();
        let mut index = RepetitionIndex::new(2, 3);
        index.multiplier = 0;
        for p in doc.paragraphs.iter().rev() {
            index.insert(p);
        }
        let mut scan = RepetitionScan::new(&index);
        assert!(!scan.advance(&index, &doc, &lex, 2, 2, |_| panic!("validation emitted an occurrence")));
        let removed = doc.paragraphs[0].id;
        let end = doc.paragraphs[1].span.start;
        doc.replace(Span::new(0, end), "").unwrap();
        index.remove(removed);
        let mut emitted = Vec::new();
        assert!(scan.advance(&index, &doc, &lex, 2, 64, |hit| {
            assert_eq!(hit.phrase.as_str(), "copper gate rests");
            assert_eq!(hit.count, 2);
            emitted.push((hit.owner, hit.span));
        }));
        let expected = repeats(&doc, &lex, 2, 3, 2);
        assert_eq!(expected.len(), 1);
        let owners = doc.paragraphs.iter().map(|p| p.id);
        assert_eq!(emitted, owners.zip(expected[0].spans.iter().copied()).collect::<Vec<_>>());
        let nearby = index.nearby_repeats(&doc, &lex, 2, 4, true);
        assert_eq!(nearby.len(), 1);
        assert_eq!(nearby[0].spans, expected[0].spans);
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
