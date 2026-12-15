use foldhash::{HashMap, HashMapExt, HashSet};
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::Lexicons;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Overused {
    pub word: String,
    pub count: usize,
    pub document_per_million: f64,
    pub baseline_per_million: f64,
    pub ratio: f64,
}

/// Conservative word rates learned from separate, comparable samples of an author's prose.
pub struct AuthorBaseline {
    rates: HashMap<String, f64>,
}

impl AuthorBaseline {
    /// Each sample has equal weight. Use at least three reference texts of 100 words each.
    ///
    /// # Errors
    /// Returns an error when there are too few sufficiently long references.
    pub fn fit(references: &[Document], lex: &Lexicons) -> Result<Self, &'static str> {
        let mut rates: HashMap<&str, Vec<f64>> = HashMap::new();
        let mut samples = 0;
        for doc in references.iter().filter(|doc| doc.word_count() >= 100) {
            samples += 1;
            let scale = 1_000_000.0 / doc.word_count() as f64;
            for (word, count) in doc.frequencies().filter(|(word, _)| !lex.stopwords.contains(word)) {
                rates.entry(word).or_default().push(count as f64 * scale);
            }
        }
        if samples < 3 {
            return Err("an author baseline requires three references of at least 100 words each");
        }
        let rates = rates
            .into_iter()
            .filter_map(|(word, mut observed)| {
                if observed.len() <= samples / 2 {
                    return None;
                }
                observed.resize(samples, 0.0);
                let center = median(&mut observed);
                for rate in &mut observed {
                    *rate = (*rate - center).abs();
                }
                let upper = center + 3.0 * 1.4826 * median(&mut observed);
                Some((word.to_owned(), upper))
            })
            .collect();
        Ok(Self { rates })
    }

    /// Words used unusually often relative to the author's reference texts.
    pub fn overused(&self, docs: &[Document], lex: &Lexicons, min_ratio: f64, min_count: usize) -> Vec<Overused> {
        let total = docs.iter().map(Document::word_count).sum();
        rank(docs, lex, total, min_ratio, min_count, |word| self.rates.get(word).copied())
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.0
}

/// Words that occur far more often in the document than in general English usage.
/// Skips words absent from the baseline (too rare or not in the source corpus) and
/// words seen fewer than `min_count` times, since a single occurrence always produces
/// a huge but meaningless ratio against a low baseline frequency.
pub fn overused(docs: &[Document], lex: &Lexicons, min_ratio: f64, min_count: usize) -> Vec<Overused> {
    if lex.english_frequency.is_empty() {
        return Vec::new();
    }
    let total = docs.iter().map(Document::word_count).sum();
    rank(docs, lex, total, min_ratio, min_count, |word| lex.english_frequency.per_million(word))
}

fn rank(
    docs: &[Document],
    lex: &Lexicons,
    total: usize,
    min_ratio: f64,
    min_count: usize,
    baseline: impl Fn(&str) -> Option<f64>,
) -> Vec<Overused> {
    if total == 0 {
        return Vec::new();
    }
    // A character's name is frequent because the story is about them.
    let names: HashSet<&str> = docs.iter().flat_map(super::echoes::proper_nouns).collect();
    let mut counts = HashMap::<&str, usize>::new();
    for doc in docs {
        for (word, count) in doc.frequencies() {
            if lex.stopwords.contains(word) || names.contains(word) || names.contains(super::cast::base(word)) {
                continue;
            }
            *counts.entry(word).or_default() += count;
        }
    }
    let mut out: Vec<Overused> = counts
        .into_iter()
        .filter(|(_, count)| *count >= min_count)
        .filter_map(|(word, count)| {
            let baseline = baseline(word)?;
            let document_per_million = count as f64 / total as f64 * 1_000_000.0;
            let ratio = document_per_million / baseline;
            (ratio >= min_ratio).then_some(Overused {
                word: word.to_string(),
                count,
                document_per_million,
                baseline_per_million: baseline,
                ratio,
            })
        })
        .collect();
    out.sort_by(|a, b| b.ratio.partial_cmp(&a.ratio).unwrap().then_with(|| a.word.cmp(&b.word)));
    out
}
