use crate::document::Document;
use crate::lexicon::Lexicons;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

fn merged(docs: &[Document]) -> HashMap<&str, usize> {
    let mut map = HashMap::new();
    for doc in docs {
        for (word, count) in doc.frequencies() {
            *map.entry(word).or_default() += count;
        }
    }
    map
}
fn eligible(word: &str, lex: &Lexicons, include_stopwords: bool, min_length: usize) -> bool {
    (include_stopwords || !lex.stopwords.contains(word)) && word.chars().count() >= min_length
}
fn sorted(mut words: Vec<(String, usize)>) -> Vec<(String, usize)> {
    words.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    words
}

pub fn frequency(
    docs: &[Document],
    lex: &Lexicons,
    include_stopwords: bool,
    min_length: usize,
) -> Vec<(String, usize)> {
    if let [doc] = docs {
        return sorted(
            doc.frequencies()
                .filter(|(word, _)| eligible(word, lex, include_stopwords, min_length))
                .map(|(word, n)| (word.to_owned(), n))
                .collect(),
        );
    }
    sorted(
        merged(docs)
            .into_iter()
            .filter(|(word, _)| eligible(word, lex, include_stopwords, min_length))
            .map(|(word, n)| (word.to_owned(), n))
            .collect(),
    )
}

/// Retains only the requested leaders: O(vocabulary * log(limit)) and no
/// additional single-document frequency table or discarded string copies.
pub fn top(
    docs: &[Document],
    lex: &Lexicons,
    include_stopwords: bool,
    min_length: usize,
    limit: usize,
) -> Vec<(String, usize)> {
    if limit == 0 {
        return Vec::new();
    }
    if let [doc] = docs {
        rank(doc.frequencies(), lex, include_stopwords, min_length, limit)
    } else {
        rank(merged(docs).into_iter(), lex, include_stopwords, min_length, limit)
    }
}
fn rank<'a>(
    words: impl Iterator<Item = (&'a str, usize)>,
    lex: &Lexicons,
    include_stopwords: bool,
    min_length: usize,
    limit: usize,
) -> Vec<(String, usize)> {
    let mut best = BinaryHeap::new();
    for (word, count) in words {
        if !eligible(word, lex, include_stopwords, min_length) {
            continue;
        }
        let key = (count, Reverse(word));
        if best.len() < limit {
            best.push(Reverse(key));
        } else if best.peek().is_some_and(|Reverse(worst)| key > *worst) {
            *best.peek_mut().unwrap() = Reverse(key);
        }
    }
    sorted(best.into_iter().map(|Reverse((count, Reverse(word)))| (word.to_owned(), count)).collect())
}
