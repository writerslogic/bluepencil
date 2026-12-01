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
    select_repeats(min, max, min_count, lex, |n| ngram::collect(doc.sentences().map(|s| s.words.as_slice()), n))
}

fn select_repeats(
    min: usize,
    max: usize,
    min_count: usize,
    lex: &Lexicons,
    mut grams: impl FnMut(usize) -> std::collections::HashMap<String, Vec<Span>>,
) -> Vec<Repeat> {
    let mut found: Vec<Repeat> = Vec::new();
    // Spans already claimed by a longer repeat (n descends from `max`), sorted by start.
    // Bounded by `max_len`, the widest span seen, so a containment query only has to
    // scan the handful of covered spans that could possibly reach far enough to contain
    // it, instead of every span found so far.
    let mut covered: Vec<Span> = Vec::new();
    let mut max_len: usize = 0;
    for n in (min..=max).rev() {
        let grams = grams(n);
        let mut level = Vec::new();
        for (phrase, spans) in grams {
            if spans.len() < min_count || phrase.split(' ').all(|w| lex.stopwords.contains(w)) {
                continue;
            }
            let fresh = spans.iter().filter(|s| !is_covered(&covered, max_len, **s)).count();
            if fresh < min_count {
                continue;
            }
            for &s in &spans {
                max_len = max_len.max(s.len());
            }
            level.push(Repeat { phrase, words: n, count: spans.len(), spans });
        }
        covered.extend(level.iter().flat_map(|r| r.spans.iter().copied()));
        covered.sort_unstable_by_key(|s| s.start);
        found.extend(level);
    }
    found.sort_by(|a, b| b.count.cmp(&a.count).then(b.words.cmp(&a.words)).then_with(|| a.phrase.cmp(&b.phrase)));
    found
}

/// Whether any span in `covered` (sorted by `start`, none longer than `max_len`) contains `s`.
/// A containing span must start no earlier than `s.end - max_len` (or it couldn't reach
/// `s.end`) and no later than `s.start`, so the search window is bounded regardless of
/// how many spans have been found so far.
fn is_covered(covered: &[Span], max_len: usize, s: Span) -> bool {
    let lo = covered.partition_point(|c| c.start < s.end.saturating_sub(max_len));
    let hi = covered.partition_point(|c| c.start <= s.start);
    covered[lo..hi].iter().any(|c| c.contains(s))
}

/// Optional sentence-bounded n-gram occurrence index. Offsets are paragraph-relative,
/// so moving a scene only changes the caller's paragraph origin table.
#[derive(Default)]
pub struct RepetitionIndex {
    min: usize,
    max: usize,
    groups: std::collections::BTreeMap<
        usize,
        std::collections::HashMap<std::sync::Arc<String>, std::collections::BTreeMap<u64, Vec<Span>>>,
    >,
    owners: std::collections::HashMap<u64, Vec<(usize, std::sync::Arc<String>)>>,
    bytes: usize,
}

impl RepetitionIndex {
    pub fn new(min: usize, max: usize) -> Self {
        Self { min, max, ..Default::default() }
    }
    pub fn bounds(&self) -> (usize, usize) {
        (self.min, self.max)
    }
    pub fn contains(&self, owner: u64) -> bool {
        self.owners.contains_key(&owner)
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes
    }
    pub fn remove(&mut self, owner: u64) {
        if let Some(keys) = self.owners.remove(&owner) {
            self.bytes = self
                .bytes
                .saturating_sub(keys.capacity() * std::mem::size_of::<(usize, std::sync::Arc<String>)>() + 64);
            for (n, key) in keys {
                let groups = self.groups.get_mut(&n).unwrap();
                let occurrences = groups.get_mut(&key).unwrap();
                if let Some(spans) = occurrences.remove(&owner) {
                    self.bytes = self.bytes.saturating_sub(spans.capacity() * std::mem::size_of::<Span>() + 96);
                }
                if occurrences.is_empty() {
                    self.bytes = self.bytes.saturating_sub(key.capacity() + 128);
                    groups.remove(&key);
                }
            }
        }
    }
    pub fn insert(&mut self, paragraph: &crate::Paragraph) {
        if self.contains(paragraph.id) {
            return;
        }
        let mut keys = Vec::new();
        for n in self.min..=self.max {
            let groups = self.groups.entry(n).or_default();
            for (phrase, mut spans) in ngram::collect(paragraph.sentences.iter().map(|s| s.words.as_slice()), n) {
                let key = match groups.get_key_value(&phrase) {
                    Some((key, _)) => key.clone(),
                    None => {
                        self.bytes += phrase.capacity() + 128;
                        let key = std::sync::Arc::new(phrase);
                        groups.insert(key.clone(), Default::default());
                        key
                    }
                };
                for span in &mut spans {
                    span.start -= paragraph.span.start;
                    span.end -= paragraph.span.start;
                }
                self.bytes += spans.capacity() * std::mem::size_of::<Span>() + 96;
                groups.get_mut(&key).unwrap().insert(paragraph.id, spans);
                keys.push((n, key));
            }
        }
        self.bytes += keys.capacity() * std::mem::size_of::<(usize, std::sync::Arc<String>)>() + 64;
        self.owners.insert(paragraph.id, keys);
    }
    pub fn repeats(&self, doc: &Document, lex: &Lexicons, min_count: usize) -> Vec<Repeat> {
        let origins: std::collections::HashMap<_, _> = doc.paragraphs.iter().map(|p| (p.id, p.span.start)).collect();
        select_repeats(self.min, self.max, min_count, lex, |n| {
            self.groups
                .get(&n)
                .into_iter()
                .flat_map(|groups| groups.iter())
                .filter_map(|(phrase, owners)| {
                    let count = owners.values().map(Vec::len).sum::<usize>();
                    if count < min_count {
                        return None;
                    }
                    let mut spans = Vec::with_capacity(count);
                    for (owner, occurrences) in owners {
                        let origin = origins[owner];
                        spans.extend(occurrences.iter().map(|s| Span::new(s.start + origin, s.end + origin)));
                    }
                    spans.sort_unstable();
                    Some((phrase.as_str().to_owned(), spans))
                })
                .collect()
        })
    }
}
