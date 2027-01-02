use crate::document::{Document, Word};
use crate::span::Span;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

type NgramOccurrences<'a> = (&'a [Word], Vec<Span>);

pub(crate) fn phrase<'a>(words: impl Iterator<Item = &'a str> + Clone) -> String {
    let len = words.clone().map(|w| w.len() + 1).sum::<usize>().saturating_sub(1);
    let mut text = String::with_capacity(len);
    for (i, word) in words.enumerate() {
        if i != 0 {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

/// Rolling fingerprints select buckets; full token equality verifies every collision.
/// Only distinct phrases allocate a string, regardless of occurrence count.
pub fn collect<'a>(sentences: impl Iterator<Item = &'a [Word]>, n: usize) -> HashMap<String, Vec<Span>> {
    if n == 0 {
        return HashMap::new();
    }
    let mut buckets: HashMap<u64, Vec<NgramOccurrences<'_>>> = HashMap::new();
    const BASE: u64 = 0x9e3779b185ebca87;
    let (mut power, mut base, mut exponent) = (1u64, BASE, n - 1);
    while exponent > 0 {
        if exponent & 1 != 0 {
            power = power.wrapping_mul(base);
        }
        base = base.wrapping_mul(base);
        exponent >>= 1;
    }
    let mut hashes = Vec::new();
    for words in sentences {
        if words.len() < n {
            continue;
        }
        hashes.clear();
        hashes.extend(words.iter().map(|w| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            w.lower.hash(&mut h);
            h.finish()
        }));
        let mut fingerprint = hashes[..n].iter().fold(0u64, |h, &w| h.wrapping_mul(BASE).wrapping_add(w));
        for (i, win) in words.windows(n).enumerate() {
            if i > 0 {
                fingerprint = fingerprint
                    .wrapping_sub(hashes[i - 1].wrapping_mul(power))
                    .wrapping_mul(BASE)
                    .wrapping_add(hashes[i + n - 1]);
            }
            let entries = buckets.entry(fingerprint).or_default();
            let span = Span::new(win[0].span.start, win[n - 1].span.end);
            if let Some((_, spans)) =
                entries.iter_mut().find(|(key, _)| key.iter().zip(win).all(|(a, b)| a.lower == b.lower))
            {
                spans.push(span);
            } else {
                entries.push((win, vec![span]));
            }
        }
    }
    buckets
        .into_values()
        .flatten()
        .map(|(words, spans)| (phrase(words.iter().map(|w| w.lower.as_str())), spans))
        .collect()
}

/// Phrases of `min` to `max` words that occur at least `min_count` times within sentences, shortest
/// level first. Agrees with [`collect`] filtered by count.
///
/// A phrase can only be frequent if the phrases made by dropping its first or last word are, so
/// each level numbers the frequent phrases and looks only at neighbours that both have a number.
pub fn frequent<'a>(
    sentences: impl Iterator<Item = &'a [Word]>,
    min: usize,
    max: usize,
    min_count: usize,
) -> Vec<Vec<(String, Vec<Span>)>> {
    let mut words: Vec<&Word> = Vec::new();
    let mut ends = Vec::new();
    for sentence in sentences {
        words.extend(sentence);
        ends.resize(words.len(), false);
        if let Some(end) = ends.last_mut() {
            *end = true;
        }
    }
    let mut vocabulary = HashMap::new();
    let mut keys: Vec<(u64, u32)> = Vec::with_capacity(words.len());
    for (at, word) in words.iter().enumerate() {
        let next = vocabulary.len() as u64;
        keys.push((*vocabulary.entry(word.lower.as_str()).or_insert(next), at as u32));
    }
    frequent_levels(
        keys,
        &ends,
        min,
        max,
        min_count,
        |at, n| phrase(words[at..at + n].iter().map(|w| w.lower.as_str())),
        |at, n| Span::new(words[at].span.start, words[at + n - 1].span.end),
    )
}

/// A single document already has a common vocabulary across every sentence.
pub(crate) fn frequent_in(doc: &Document, min: usize, max: usize, min_count: usize) -> Vec<Vec<(String, Vec<Span>)>> {
    let mut keys = Vec::with_capacity(doc.word_count());
    let mut ends = vec![false; doc.word_count()];
    let mut starts = Vec::with_capacity(doc.paragraphs.len());
    for p in &doc.paragraphs {
        let base = keys.len();
        starts.push(base);
        keys.extend(p.tokens.words.iter().enumerate().map(|(i, t)| (u64::from(t.sym), (base + i) as u32)));
        for sentence in &p.tokens.sentences {
            if sentence.end > sentence.first {
                ends[base + sentence.end as usize - 1] = true;
            }
        }
    }
    let locate = |at| {
        let i = starts.partition_point(|&start| start <= at) - 1;
        (&doc.paragraphs[i], at - starts[i])
    };
    frequent_levels(
        keys,
        &ends,
        min,
        max,
        min_count,
        |at, n| {
            let (p, start) = locate(at);
            phrase(p.tokens.words[start..start + n].iter().map(|t| doc.lower(t.sym)))
        },
        |at, n| {
            let (p, start) = locate(at);
            Span::new(p.word_span(start).start, p.word_span(start + n - 1).end)
        },
    )
}

fn frequent_levels(
    mut keys: Vec<(u64, u32)>,
    ends: &[bool],
    min: usize,
    max: usize,
    min_count: usize,
    text: impl Fn(usize, usize) -> String,
    span: impl Fn(usize, usize) -> Span,
) -> Vec<Vec<(String, Vec<Span>)>> {
    const RARE: u32 = u32::MAX;
    let mut numbers = vec![RARE; ends.len()];
    let mut levels = Vec::new();
    for n in 1..=max {
        if n > 1 {
            keys.clear();
            keys.extend((0..ends.len().saturating_sub(1)).filter_map(|at| {
                let (left, right) = (numbers[at], numbers[at + 1]);
                (!ends[at] && left != RARE && right != RARE)
                    .then_some((u64::from(left) << 32 | u64::from(right), at as u32))
            }));
            numbers.fill(RARE);
        }
        keys.sort_unstable();
        let mut level = Vec::new();
        for (number, group) in keys.chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() >= min_count).enumerate() {
            for &(_, at) in group {
                numbers[at as usize] = number as u32;
            }
            if n >= min {
                let spans = group.iter().map(|&(_, at)| span(at as usize, n)).collect();
                level.push((text(group[0].1 as usize, n), spans));
            }
        }
        if n >= min {
            levels.push(level);
        }
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn standalone_sentences_match_by_spelling_across_sources() {
        let words = ["Silver dawn.", "Green vines.", "A silver dawn."]
            .map(|text| crate::text::tokenize::words(text, Span::new(0, text.len())));
        let sentences = || words.iter().map(Vec::as_slice);
        let spans = vec![Span::new(0, 11), Span::new(2, 13)];
        assert_eq!(collect(sentences(), 2)["silver dawn"], spans);
        assert_eq!(frequent(sentences(), 2, 2, 2), [vec![("silver dawn".to_owned(), spans)]]);
    }

    #[test]
    fn frequent_agrees_with_collect() {
        // Repetition across sentence ends, overlaps, and sentences shorter than the phrase.
        let text = "The old red barn. The old red barn fell. Go on and on and on and on. Go. Go on. \
                    Red barn the old. No no no no no. The old red door, the old red barn.\n\nThe old red barn.";
        let doc = Document::mechanical("t", text, Format::Plain);
        let owned: Vec<_> = doc.sentences().map(|s| crate::text::tokenize::words(text, s.span)).collect();
        let sentences = || owned.iter().map(Vec::as_slice);
        for min_count in 1..=4 {
            for (min, max) in [(1, 1), (1, 6), (3, 5), (4, 12)] {
                let levels = frequent(sentences(), min, max, min_count);
                assert_eq!(levels.len(), max + 1 - min);
                let indexed = frequent_in(&doc, min, max, min_count);
                assert_eq!(indexed.len(), levels.len());
                for (n, (mut found, mut direct)) in (min..).zip(levels.into_iter().zip(indexed)) {
                    let mut expected: Vec<_> =
                        collect(sentences(), n).into_iter().filter(|(_, spans)| spans.len() >= min_count).collect();
                    expected.sort();
                    found.sort();
                    direct.sort();
                    assert_eq!(found, expected, "{n} words, {min_count} times");
                    assert_eq!(direct, expected, "{n} words, {min_count} times");
                }
            }
        }
        assert!(frequent(std::iter::empty(), 1, 3, 1).iter().all(Vec::is_empty));
    }
}
