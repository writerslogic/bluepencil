use foldhash::{HashMap, HashMapExt, HashSet};
use schemars::JsonSchema;
use serde::Serialize;

use super::Finding;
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
        rank(docs, lex, total, min_ratio, min_count, 0.0, |word| self.rates.get(word).copied())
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
    rank(docs, lex, total, min_ratio, min_count, 0.0, |word| lex.english_frequency.per_million(word))
}

/// Count overused words for a standalone check. Read names only if a candidate could be a name.
#[cfg(feature = "graph")]
pub fn count_excluding_names(doc: &mut Document, lex: &Lexicons, config: &crate::AnalysisConfig) -> Option<usize> {
    use crate::Coverage;
    let candidates = overused(std::slice::from_ref(doc), lex, 3.0, 3);
    if doc.evidence_status().names == Coverage::Complete {
        return Some(candidates.len());
    }
    if !candidates.iter().any(|c| doc.possible_name(&c.word) || super::cast::base(&c.word) != c.word) {
        return Some(candidates.len());
    }
    if doc.evidence_status().names == Coverage::Pending && config.extract_evidence {
        doc.set_cast(config.cast.clone().into());
        doc.set_language(&config.language);
        doc.read_by_chapter();
    }
    (doc.evidence_status().names == Coverage::Complete).then(|| {
        candidates
            .iter()
            .filter(|c| !doc.names.contains(&c.word) && !doc.names.contains(super::cast::base(&c.word)))
            .count()
    })
}

/// Located overuse against the rest of a manuscript. Supply the content word total and
/// folded-word counts for the same reference sample, excluding the current passage.
/// Installed names are excluded from the results. Speech is counted like narration.
pub fn manuscript(
    doc: &Document,
    lex: &Lexicons,
    baseline_content_words: usize,
    occurrences: impl Fn(&str) -> usize,
) -> Vec<Finding> {
    if baseline_content_words < 500 {
        return Vec::new();
    }
    let total = doc.frequencies().filter(|(word, _)| !lex.stopwords.contains(word)).map(|(_, n)| n).sum::<usize>();
    if total < 50 {
        return Vec::new();
    }
    // Compare against at least one expected occurrence but report the observed rate.
    let one = 1_000_000.0 / baseline_content_words as f64;
    let repeated =
        rank(std::slice::from_ref(doc), lex, total, 3.0, 3, one, |word| Some(occurrences(word) as f64 * one));
    if repeated.is_empty() {
        return Vec::new();
    }
    let rates: HashMap<_, _> = repeated
        .into_iter()
        .map(|item| (item.word, (item.document_per_million / 1_000.0, item.baseline_per_million / 1_000.0)))
        .collect();
    doc.words()
        .filter_map(|word| {
            let (local, elsewhere) = rates.get(word.lower.as_str())?;
            Some(Finding {
                rule: "overuse",
                message: format!(
                    "{} occurs {local:.1} times per 1,000 content words here and {elsewhere:.1} in the rest of your \
                     manuscript.",
                    word.lower
                ),
                span: word.span,
            })
        })
        .collect()
}

fn rank(
    docs: &[Document],
    lex: &Lexicons,
    total: usize,
    min_ratio: f64,
    min_count: usize,
    absent_rate: f64,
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
            let ratio = document_per_million / if baseline == 0.0 { absent_rate } else { baseline };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn compares_content_word_rates_and_reports_an_absent_word_as_zero() {
        let lex = Lexicons::shared();
        let sample = |count: usize| {
            let text = format!("Élodie and the lantern Lantern lantern {}", "cedar ".repeat(count - 4));
            Document::mechanical("sample", text, Format::Plain)
        };
        let find = |doc: &Document, total, lanterns| {
            manuscript(doc, &lex, total, |word| if word == "lantern" { lanterns } else { total - lanterns })
        };
        let doc = sample(50);
        let flags = find(&doc, 500, 0);
        assert_eq!(flags.len(), 3);
        assert_eq!(doc.text(flags[0].span), "lantern");
        assert!(flags[0].message.contains("60.0 times per 1,000 content words here and 0.0"));
        for total in [499, 500, 501] {
            assert_eq!(find(&doc, total, 0).len(), if total < 500 { 0 } else { 3 });
        }
        for count in [49, 50, 51] {
            assert_eq!(find(&sample(count), 500, 0).len(), if count < 50 { 0 } else { 3 });
        }
        for lanterns in [9, 10, 11] {
            assert_eq!(find(&doc, 500, lanterns).len(), if lanterns <= 10 { 3 } else { 0 });
        }
        for count in [499, 500, 501] {
            assert_eq!(find(&sample(count), 500, 0).len(), if count <= 500 { 3 } else { 0 });
        }
    }
}
