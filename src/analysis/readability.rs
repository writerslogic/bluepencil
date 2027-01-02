use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Span;
use crate::document::Document;
use crate::stats::readability::{DifficultWords, Readability, ReadabilityTotals};
use crate::text::sentence;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SectionReadability {
    pub title: String,
    pub scores: Readability,
}

pub fn document(doc: &Document) -> Readability {
    doc.readability_totals().score()
}

pub fn sections(doc: &Document) -> Vec<SectionReadability> {
    doc.sections()
        .map(|(section, paragraphs)| {
            let totals = paragraphs.iter().map(|p| doc.paragraph_readability(p));
            SectionReadability {
                title: doc.section_title(section).to_string(),
                scores: totals.fold(ReadabilityTotals::default(), ReadabilityTotals::merge).score(),
            }
        })
        .collect()
}

/// McLaughlin's 30-sentence SMOG sample, reusing the document's word spans.
/// Returns no grade for fewer than 30 complete sentences.
pub fn smog(doc: &Document) -> Option<f64> {
    blue_pencil_smog(doc).grade
}

/// Counting conventions for English readability.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadabilityMethod {
    /// Joined compounds, alphanumeric characters and a restricted Fog numerator.
    #[default]
    BluePencil,
    /// Alphabetic runs and characters, all polysyllables, and two-decimal scores.
    Lens,
}

/// Whether this method has a usable sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Complete,
    InsufficientSample,
    UnsupportedLanguage,
}

/// Sample positions are half-open UTF-8 byte ranges in the measured document.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SmogAnalysis {
    pub method: &'static str,
    pub availability: Availability,
    pub grade: Option<f64>,
    pub total_sentence_count: usize,
    pub eligible_sentence_count: usize,
    pub polysyllable_count: usize,
    pub sampled_sentences: Vec<Span>,
}

impl SmogAnalysis {
    fn unavailable(availability: Availability, total_sentence_count: usize) -> Self {
        Self {
            method: "mclaughlin_1969_equation_d_30_sentence_sample",
            availability,
            grade: None,
            total_sentence_count,
            eligible_sentence_count: 0,
            polysyllable_count: 0,
            sampled_sentences: Vec::new(),
        }
    }
}

/// Raw denominators, document scores and paragraph-level Flesch–Kincaid variation.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReadabilityAnalysis {
    pub method: ReadabilityMethod,
    pub availability: Availability,
    pub totals: ReadabilityTotals,
    pub scores: Option<Readability>,
    pub dale_chall_difficult: Option<usize>,
    pub dale_chall: Option<f64>,
    pub per_paragraph_fkgl: Vec<f64>,
    pub readability_variance: Option<f64>,
    pub smog: SmogAnalysis,
}

impl ReadabilityAnalysis {
    pub(crate) fn retained_bytes(&self) -> usize {
        self.per_paragraph_fkgl.capacity() * size_of::<f64>()
            + self.smog.sampled_sentences.capacity() * size_of::<Span>()
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

impl ReadabilityMethod {
    fn precision(self, value: f64) -> f64 {
        match self {
            Self::BluePencil => value,
            Self::Lens => round2(value),
        }
    }
}

fn sample<T: Copy, I: Iterator<Item = T>>(
    text: &str,
    sentences: impl Fn() -> I,
    span: impl Fn(T) -> Span,
    polysyllables: impl Fn(T) -> usize,
    method: ReadabilityMethod,
) -> SmogAnalysis {
    let mut analysis = SmogAnalysis::unavailable(Availability::InsufficientSample, 0);
    let eligible = |item| {
        let sentence = span(item).slice(text);
        sentence.trim_end_matches(['"', '\'', '’', '”', ')', ']']).ends_with(['.', '!', '?'])
            && sentence.chars().any(char::is_alphabetic)
    };
    for item in sentences() {
        analysis.total_sentence_count += 1;
        analysis.eligible_sentence_count += usize::from(eligible(item));
    }
    let count = analysis.eligible_sentence_count;
    if count >= 30 {
        analysis.sampled_sentences.reserve_exact(30);
        let middle = (count - 10) / 2;
        for (index, item) in sentences().filter(|&s| eligible(s)).enumerate() {
            if index < 10 || (middle..middle + 10).contains(&index) || index >= count - 10 {
                analysis.polysyllable_count += polysyllables(item);
                analysis.sampled_sentences.push(span(item));
            }
        }
        analysis.grade = Some(method.precision(1.043 * (analysis.polysyllable_count as f64).sqrt() + 3.1291));
        analysis.availability = Availability::Complete;
    }
    analysis
}

fn blue_pencil_smog(doc: &Document) -> SmogAnalysis {
    sample(
        &doc.prose,
        || doc.sentences(),
        |s| s.span,
        |s| s.words.filter(|&w| doc.syllables(w) >= 3).count(),
        ReadabilityMethod::BluePencil,
    )
}

#[derive(Debug, Clone)]
pub(crate) struct LensParagraph {
    totals: ReadabilityTotals,
    difficult: DifficultWords,
    polysyllables: Vec<usize>,
}

impl LensParagraph {
    fn measure(text: &str, span: Span, words: Option<&mut std::iter::Peekable<impl Iterator<Item = Span>>>) -> Self {
        let sentences = sentence::lens_spans(text).count();
        let (totals, difficult, polysyllables) = if let Some(words) = words {
            while words.next_if(|s| s.start < span.start).is_some() {}
            let local =
                std::iter::from_fn(|| words.next_if(|s| s.start < span.end)).map(|s| s.shifted(-(span.start as isize)));
            ReadabilityTotals::lens_from_words(text, sentences, true, local)
        } else {
            ReadabilityTotals::lens(text, sentences, true)
        };
        Self { totals, difficult, polysyllables }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.polysyllables.capacity() * size_of::<usize>()
    }
}

fn lens_polysyllables(doc: &Document, span: Span) -> usize {
    let first = doc.paragraphs.partition_point(|p| p.span.end <= span.start);
    let mut count = 0;
    for p in doc.paragraphs[first..].iter().take_while(|p| p.span.start < span.end) {
        let offsets = &p.lens.get().expect("all paragraphs measured before sampling").polysyllables;
        let before = |end| offsets.partition_point(|&offset| p.span.start + offset < end);
        count += before(span.end) - before(span.start);
    }
    count
}

#[derive(Debug, Clone)]
pub(crate) struct LensAnalysis {
    sentences: Vec<Span>,
    result: OnceLock<(ReadabilityAnalysis, usize)>,
}

impl LensAnalysis {
    fn cached(doc: &Document) -> &Self {
        doc.lens_analysis.get_or_init(|| {
            Box::new(Self { sentences: sentence::lens_spans(&doc.prose).collect(), result: OnceLock::new() })
        })
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + self.sentences.capacity() * size_of::<Span>()
            + self.result.get().map_or(0, |(report, paragraphs)| paragraphs + report.retained_bytes())
    }

    pub(crate) fn paragraph_bytes(&self) -> Option<usize> {
        self.result.get().map(|(_, bytes)| *bytes)
    }

    fn measure(&self, doc: &Document) -> (ReadabilityAnalysis, usize) {
        let mut totals = ReadabilityTotals::default();
        let mut grades = Vec::with_capacity(doc.paragraphs.len());
        let mut difficult = 0;
        let mut bytes = 0;
        let mut from = 0;
        let mut sentence_start = true;
        // Only plain prose guarantees that every paragraph cut falls between words.
        let mut words =
            doc.alphabetic.get().filter(|_| doc.format == crate::Format::Plain).map(|r| r.iter().peekable());
        for p in &doc.paragraphs {
            let paragraph = p
                .lens
                .get_or_init(|| Box::new(LensParagraph::measure(p.span.slice(&doc.prose), p.span, words.as_mut())));
            bytes += paragraph.retained_bytes();
            totals = totals.merge(paragraph.totals);
            if paragraph.totals.words != 0 {
                grades.push(round2(paragraph.totals.score().flesch_kincaid_grade));
            }
            sentence_start |= doc.prose[from..p.span.start].contains(['.', '!', '?', '…']);
            let proper = paragraph.difficult.initial_capital && !sentence_start;
            difficult += paragraph.difficult.count - usize::from(proper);
            sentence_start = paragraph.difficult.ends_sentence;
            from = p.span.end;
        }
        // A fragment can span blank lines, so the global sentence count is not generally additive.
        totals.sentences = self.sentences.len();
        let smog = sample(
            &doc.prose,
            || self.sentences.iter().copied(),
            |span| span,
            |span| lens_polysyllables(doc, span),
            ReadabilityMethod::Lens,
        );
        (report(ReadabilityMethod::Lens, totals, grades, Some(difficult), smog), bytes)
    }
}

/// Reusable Lens boundaries, independent of the optional syllable and dictionary work.
pub fn lens_sentences(doc: &Document) -> &[Span] {
    &LensAnalysis::cached(doc).sentences
}

fn report(
    method: ReadabilityMethod,
    totals: ReadabilityTotals,
    mut grades: Vec<f64>,
    difficult: Option<usize>,
    smog: SmogAnalysis,
) -> ReadabilityAnalysis {
    let availability = if smog.availability == Availability::UnsupportedLanguage {
        Availability::UnsupportedLanguage
    } else if totals.words == 0 || totals.sentences == 0 {
        Availability::InsufficientSample
    } else {
        Availability::Complete
    };
    let scores = (availability == Availability::Complete).then(|| {
        let scores = totals.score();
        Readability {
            flesch_reading_ease: method.precision(scores.flesch_reading_ease),
            flesch_kincaid_grade: method.precision(scores.flesch_kincaid_grade),
            gunning_fog: method.precision(scores.gunning_fog),
            coleman_liau: method.precision(scores.coleman_liau),
            automated_readability: method.precision(scores.automated_readability),
            ..scores
        }
    });
    if let (Some(scores), [grade]) = (scores, grades.as_mut_slice()) {
        *grade = scores.flesch_kincaid_grade;
    }
    let readability_variance = (!grades.is_empty()).then(|| {
        let n = grades.len() as f64;
        let mean = grades.iter().sum::<f64>() / n;
        method.precision(grades.iter().map(|grade| (grade - mean).powi(2)).sum::<f64>() / n)
    });
    ReadabilityAnalysis {
        method,
        availability,
        totals,
        scores,
        dale_chall_difficult: difficult,
        dale_chall: difficult.and_then(|n| totals.dale_chall(n)).map(round2),
        per_paragraph_fkgl: grades,
        readability_variance,
        smog,
    }
}

/// Measure using explicit counting conventions and English-language support.
pub fn measure(doc: &Document, method: ReadabilityMethod, english: bool) -> ReadabilityAnalysis {
    if !english {
        let totals = match method {
            ReadabilityMethod::BluePencil => ReadabilityTotals::of(doc.sentences(), &doc.prose, |_| 0),
            ReadabilityMethod::Lens => {
                ReadabilityTotals::lens_from_words(
                    &doc.prose,
                    lens_sentences(doc).len(),
                    false,
                    doc.stream_alphabetic_words(),
                )
                .0
            }
        };
        let smog = SmogAnalysis::unavailable(Availability::UnsupportedLanguage, totals.sentences);
        return report(method, totals, Vec::new(), None, smog);
    }
    match method {
        ReadabilityMethod::BluePencil => doc
            .blue_analysis
            .get_or_init(|| {
                let grades = doc.paragraphs.iter().map(|p| doc.paragraph_readability(p).score().flesch_kincaid_grade);
                Box::new(report(method, doc.readability_totals(), grades.collect(), None, blue_pencil_smog(doc)))
            })
            .as_ref()
            .clone(),
        ReadabilityMethod::Lens => {
            let lens = LensAnalysis::cached(doc);
            lens.result.get_or_init(|| lens.measure(doc)).0.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn named_methods_preserve_different_denominators_and_rounding() {
        let doc = Document::mechanical("test", "Beautiful robots re-read A7.", Format::Plain);
        let blue = measure(&doc, ReadabilityMethod::BluePencil, true);
        let lens = measure(&doc, ReadabilityMethod::Lens, true);
        assert_eq!(blue.scores, Some(document(&doc)));
        assert_eq!(blue.totals.words, 4);
        assert_eq!(lens.totals.words, 5);
        assert_eq!(blue.totals.letters, lens.totals.letters + 1);
        assert_eq!(lens.totals.complex, 1);
        assert_eq!(blue.totals.complex, 0);
        let simple = Document::mechanical("test", "The cat sat on the mat. The dog ran to the park.", Format::Plain);
        let result = measure(&simple, ReadabilityMethod::Lens, true);
        assert_eq!(
            result.totals,
            ReadabilityTotals { words: 12, sentences: 2, letters: 35, syllables: 12, complex: 0 }
        );
        assert_eq!(result.scores.unwrap().flesch_kincaid_grade, -1.45);
        assert_eq!(result.scores.unwrap().automated_readability, -4.69);
        assert_eq!(result.dale_chall_difficult, Some(0));
        assert_eq!(result.dale_chall, Some(0.3));
    }

    #[test]
    fn smog_uses_complete_sentences_and_distinct_ordered_sample_ranges() {
        for count in [29, 30, 31] {
            let sentences: Vec<_> = (0..count).map(|i| if i == 20 { "“Beautiful!”" } else { "“Go!”" }).collect();
            let text = format!("{}\n\nUnfinished", sentences.join(" "));
            let doc = Document::mechanical("test", text, Format::Plain);
            for method in [ReadabilityMethod::BluePencil, ReadabilityMethod::Lens] {
                let result = measure(&doc, method, true).smog;
                assert_eq!(result.total_sentence_count, count + 1);
                assert_eq!(result.eligible_sentence_count, count);
                if count < 30 {
                    assert_eq!(result.availability, Availability::InsufficientSample);
                    assert_eq!(result.grade, None);
                    assert!(result.sampled_sentences.is_empty());
                } else {
                    assert_eq!(result.availability, Availability::Complete);
                    assert_eq!(result.sampled_sentences.len(), 30);
                    assert!(result.sampled_sentences.windows(2).all(|pair| pair[0].end <= pair[1].start));
                    assert_eq!(result.polysyllable_count, usize::from(count == 30));
                    assert_eq!(result.sampled_sentences[20].slice(&doc.prose), sentences[count - 10]);
                    let grade = if count == 30 { 4.1721 } else { 3.1291 };
                    assert!((result.grade.unwrap() - method.precision(grade)).abs() < 1e-10);
                }
            }
        }
    }

    #[test]
    fn sparse_and_unsupported_samples_do_not_receive_a_grade() {
        for method in [ReadabilityMethod::BluePencil, ReadabilityMethod::Lens] {
            let sparse = Document::mechanical("test", "123. 😀", Format::Plain);
            let result = measure(&sparse, method, true);
            assert_eq!(result.availability, Availability::InsufficientSample);
            assert_eq!(result.scores, None);
            assert_eq!(result.readability_variance, None);
            let chinese = Document::mechanical("test", "他说「走吧。」然后走了！", Format::Plain);
            let result = measure(&chinese, method, false);
            assert_eq!(result.availability, Availability::UnsupportedLanguage);
            assert_eq!(result.smog.availability, Availability::UnsupportedLanguage);
            assert!(result.scores.is_none() && result.smog.grade.is_none() && result.dale_chall.is_none());
            assert!(chinese.paragraphs[0].lens.get().is_none());
        }
    }

    #[test]
    fn lens_composes_fragments_without_inventing_sentence_or_proper_noun_boundaries() {
        let text = "The dog saw\n\nQuorvex at home.\n\n* * *\n\nThe cat sat.";
        let doc = Document::mechanical("test", text, Format::Plain);
        assert_eq!(lens_sentences(&doc).len(), 2);
        assert!(doc.paragraphs.iter().all(|p| p.lens.get().is_none()));
        let result = measure(&doc, ReadabilityMethod::Lens, true);
        assert_eq!(result.totals.sentences, 2);
        assert_eq!(result.dale_chall_difficult, Some(0));
        assert_eq!(result.per_paragraph_fkgl.len(), 3);
        assert_eq!(result, measure(&doc, ReadabilityMethod::Lens, true));
    }

    #[test]
    fn dale_chall_counts_each_lens_word_once_across_accents_and_joiners() {
        let text = "quorvex\u{0301}zyxwv quorvex\u{200C}zyxwv quorvex\u{200D}zyxwv.";
        let doc = Document::mechanical("test", text, Format::Plain);
        let unsupported = measure(&doc, ReadabilityMethod::Lens, false);
        assert_eq!(unsupported.availability, Availability::UnsupportedLanguage);
        assert_eq!(unsupported.totals.syllables, 0);
        assert_eq!(unsupported.dale_chall_difficult, None);
        assert!(doc.paragraphs[0].lens.get().is_none());
        let report = measure(&doc, ReadabilityMethod::Lens, true);
        assert_eq!(report.totals.words, 3);
        assert_eq!(unsupported.totals.words, report.totals.words);
        assert_eq!(unsupported.totals.letters, report.totals.letters);
        assert_eq!(report.dale_chall_difficult, Some(3));
    }

    #[test]
    fn inline_markup_cannot_create_extra_words_or_syllables() {
        let formatted = Document::mechanical("test", "<p>Beau<b>ti</b>ful 你<i>好</i>!</p>", Format::Html);
        let plain = Document::mechanical("test", "Beautiful 你好!", Format::Plain);
        let lens = |doc: &Document| measure(doc, ReadabilityMethod::Lens, true);
        assert_eq!(lens(&formatted), lens(&plain));
        assert_eq!(crate::text::paragraph::editor_counts(&formatted), crate::text::paragraph::editor_counts(&plain));
    }
}
