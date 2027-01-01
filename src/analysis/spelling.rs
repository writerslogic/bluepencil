//! English word list for the spelling check: SCOWL size 70 with American, British and
//! Canadian spellings and their common variants. Source, command and licence are in
//! `data/spelling-LICENSE`.

mod word_hash;
use crate::lexicon::frequency;
use word_hash::bucket;

/// Lowercase ASCII words of three or more letters, one per line, grouped by [`bucket`].
static WORDS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_words.txt"));
/// Each bucket's start in `WORDS`, then the end of the last bucket, as little-endian `u32`s.
static STARTS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_starts.bin"));

/// True when `word`, already lowercase, is an accepted English spelling.
pub fn contains(word: &str) -> bool {
    let word = word.as_bytes();
    let (starts, _) = STARTS.as_chunks::<4>();
    let at = bucket(word);
    let [start, end] = [starts[at], starts[at + 1]].map(|s| u32::from_le_bytes(s) as usize);
    !word.is_empty() && WORDS[start..end].split(|&b| b == b'\n').any(|w| w == word)
}

/// Lens spelling frequency, zero for unlisted forms.
pub fn zipf_frequency(word: &str) -> f32 {
    frequency::lens(&word.to_lowercase()).unwrap_or_default() as f32
}

/// The suggestible words as a trie, written by `spelling/build.rs`.
const SUGGESTIONS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_suggestions.bin"));
const MAX_DISTANCE: usize = 2;
pub(super) const MAX_QUERY_CHARS: usize = SpellingIndex::new().max_length + MAX_DISTANCE;

struct Node {
    character: u32,
    child: Option<usize>,
    sibling: Option<usize>,
    /// Index into the frequency table, when a word ends here.
    word: Option<usize>,
}

struct SpellingIndex {
    nodes: &'static [[u8; 8]],
    max_length: usize,
}

impl SpellingIndex {
    const fn new() -> Self {
        let (max_length, nodes) = SUGGESTIONS.split_first_chunk().expect("embedded trie");
        Self { nodes: nodes.as_chunks().0, max_length: u32::from_le_bytes(*max_length) as usize }
    }

    fn node(&self, at: usize) -> Node {
        let bits = u64::from_le_bytes(self.nodes[at]);
        let field = |from: u32, to: u32| (bits >> from) as usize & ((1 << (to - from)) - 1);
        let (sibling, word) = (field(22, 42), field(42, 64));
        Node {
            character: field(0, 21) as u32,
            child: (field(21, 22) != 0).then_some(at + 1),
            sibling: (sibling != 0).then_some(sibling),
            word: word.checked_sub(1),
        }
    }

    fn search(
        &self,
        mut next: Option<usize>,
        query: &[u32],
        previous: &[usize],
        rows: &mut [Vec<usize>],
        depth: usize,
        matches: &mut Vec<(usize, usize)>,
    ) {
        let Some((current, remaining_rows)) = rows.split_first_mut() else {
            return;
        };
        let lo = depth.saturating_sub(MAX_DISTANCE).max(1);
        let hi = (depth + MAX_DISTANCE).min(query.len());
        while let Some(at) = next {
            let entry = self.node(at);
            current[0] = depth;
            if lo > 1 {
                current[lo - 1] = MAX_DISTANCE + 1;
            }
            if hi < query.len() {
                current[hi + 1] = MAX_DISTANCE + 1;
            }
            let mut minimum = current[0];
            for column in lo..=hi {
                current[column] = (previous[column] + 1)
                    .min(current[column - 1] + 1)
                    .min(previous[column - 1] + usize::from(entry.character != query[column - 1]));
                minimum = minimum.min(current[column]);
            }
            if depth.abs_diff(query.len()) <= MAX_DISTANCE
                && current[query.len()] <= MAX_DISTANCE
                && let Some(word) = entry.word
            {
                matches.push((word, current[query.len()]));
            }
            if minimum <= MAX_DISTANCE {
                self.search(entry.child, query, current, remaining_rows, depth + 1, matches);
            }
            next = entry.sibling;
        }
    }
}

/// Conservative Levenshtein-distance suggestions, ordered by distance, descending
/// frequency, then lexical order. The query is lowercased, like `zipf_frequency`, and
/// candidates retain its first character.
pub fn spelling_suggestions(word: &str, limit: usize) -> Vec<String> {
    filtered_spelling_suggestions(word, limit, |_, _| true)
}

pub(crate) fn filtered_spelling_suggestions(
    word: &str,
    limit: usize,
    accept: impl Fn(&str, f32) -> bool,
) -> Vec<String> {
    if limit == 0 || word.is_empty() {
        return Vec::new();
    }
    if word.len() > MAX_QUERY_CHARS * 4 {
        return Vec::new();
    }
    let word = word.to_lowercase();
    let word = word.as_str();
    let index = SpellingIndex::new();
    let length = word.chars().count();
    if length > MAX_QUERY_CHARS {
        return Vec::new();
    }
    let query: Vec<u32> = word.chars().map(u32::from).collect();
    let mut first = index.node(0);
    while first.character != query[0] {
        let Some(sibling) = first.sibling else {
            return Vec::new();
        };
        first = index.node(sibling);
    }
    let suffix = &query[1..];
    let previous: Vec<usize> = (0..=suffix.len()).collect();
    let mut rows = vec![
        vec![MAX_DISTANCE + 1; suffix.len() + 1];
        (suffix.len() + MAX_DISTANCE).min(index.max_length.saturating_sub(1))
    ];
    let mut candidates = Vec::new();
    if suffix.len() <= MAX_DISTANCE
        && let Some(word) = first.word
    {
        candidates.push((word, suffix.len()));
    }
    index.search(first.child, suffix, &previous, &mut rows, 1, &mut candidates);
    let mut accepted: Vec<_> = candidates
        .into_iter()
        .filter_map(|(offset, distance)| {
            let (candidate, score) = frequency::entry(offset);
            accept(candidate, f32::from(score) / 100.0).then_some((distance, std::cmp::Reverse(score), candidate))
        })
        .collect();
    accepted.sort_unstable();
    accepted.into_iter().take(limit).map(|(_, _, word)| word.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_suggestions_preserve_first_character_case_folding_and_rank() {
        assert_eq!(spelling_suggestions("TEH", 4), ["ten", "tea", "tech", "ted"]);
        assert_eq!(spelling_suggestions("recieved", 3), ["relieved", "received", "reviewed"]);
        assert_eq!(spelling_suggestions("seperate", 4), ["separate", "separated", "separates"]);
        assert_eq!(spelling_suggestions("café", 2), ["café", "cafe"]);
        assert_eq!(spelling_suggestions("résumé", 2), ["resume"]);
        assert_eq!(spelling_suggestions("éé", 2), ["é"]);
        assert_eq!(zipf_frequency("THE"), 7.73);
        assert_eq!(zipf_frequency("0"), 5.22);
        assert_eq!(zipf_frequency("xyzzynonword"), 0.0);
        assert!(spelling_suggestions("recieved", 0).is_empty());
        assert!(spelling_suggestions("", 3).is_empty());
    }

    #[test]
    fn longest_trie_word_accepts_queries_through_the_edit_limit() {
        let index = SpellingIndex::new();
        let longest = (0..index.nodes.len())
            .filter_map(|i| index.node(i).word.map(|offset| frequency::entry(offset).0))
            .find(|word| word.chars().count() == index.max_length)
            .unwrap();
        for extra in [MAX_DISTANCE - 1, MAX_DISTANCE, MAX_DISTANCE + 1] {
            let query = format!("{longest}{}", "x".repeat(extra));
            let matches = filtered_spelling_suggestions(&query, 1, |word, _| word == longest);
            assert_eq!(!matches.is_empty(), extra <= MAX_DISTANCE);
        }
    }

    #[test]
    fn finds_every_listed_word_and_nothing_between_them() {
        let words = include_str!("../../data/spelling_words.txt").lines().collect::<Vec<_>>();
        assert!(words.len() > 140_000, "{}", words.len());
        assert!(words.windows(2).all(|pair| pair[0] < pair[1]));
        for word in &words {
            assert!(word.len() >= 3 && word.bytes().all(|b| b.is_ascii_lowercase()));
            assert!(contains(word), "{word}");
            assert!(!contains(&format!("{word}\n")));
        }
        for absent in ["", "a", "aa", "\n", "zzzzzz", "recieved", "Murmured"] {
            assert!(!contains(absent), "{absent:?}");
        }
    }
}
