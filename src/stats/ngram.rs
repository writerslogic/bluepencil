use crate::document::Word;
use crate::span::Span;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

type NgramOccurrences<'a> = (&'a [Word], Vec<Span>);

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
        .map(|(words, spans)| {
            let mut phrase = String::with_capacity(words.iter().map(|w| w.lower.len() + 1).sum::<usize>() - 1);
            for (i, w) in words.iter().enumerate() {
                if i > 0 {
                    phrase.push(' ');
                }
                phrase.push_str(&w.lower);
            }
            (phrase, spans)
        })
        .collect()
}
