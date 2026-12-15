//! Per-sentence and per-paragraph style values for charts, with totals a caller can merge into
//! scenes, chapters, or a whole manuscript.

use std::collections::HashMap;
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Sentence};
use crate::span::Span;
use crate::stats::readability::{Readability, ReadabilityTotals};

/// Words in each moving window of the lexical diversity measure (MATTR).
pub const DIVERSITY_WINDOW: usize = 50;

/// Endings that mark a word missing from `modifiers.tsv` as an adjective, as `build_modifier_lexicon.py` chose them.
const ADJECTIVE_ENDINGS: [&str; 6] = ["ous", "ful", "less", "able", "ible", "ical"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Grain {
    Sentence,
    Paragraph,
    /// Paragraphs under the same heading.
    Section,
    Document,
}

/// Counts behind the values. Totals of neighbouring units merge into the totals of the larger
/// unit, so a caller can build scenes, chapters, and books from paragraphs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileTotals {
    pub words: usize,
    pub sentences: usize,
    pub syllables: usize,
    pub letters: usize,
    /// Words of three or more syllables, as the Gunning fog index counts them.
    pub complex: usize,
    pub adjectives: usize,
    pub adverbs: usize,
    /// Commas, semicolons, colons, and dashes inside sentences.
    pub pauses: usize,
    /// Sum of the type-token ratios of the diversity windows that end in this unit.
    pub diversity_sum: f64,
    pub diversity_windows: usize,
    /// Sum of the sentences' VADER compound scores.
    pub valence_sum: f64,
}

impl ProfileTotals {
    pub fn merge(mut self, other: Self) -> Self {
        self.words += other.words;
        self.sentences += other.sentences;
        self.syllables += other.syllables;
        self.letters += other.letters;
        self.complex += other.complex;
        self.adjectives += other.adjectives;
        self.adverbs += other.adverbs;
        self.pauses += other.pauses;
        self.diversity_sum += other.diversity_sum;
        self.diversity_windows += other.diversity_windows;
        self.valence_sum += other.valence_sum;
        self
    }

    fn readability(self) -> Readability {
        ReadabilityTotals {
            words: self.words,
            sentences: self.sentences,
            syllables: self.syllables,
            complex: self.complex,
            letters: self.letters,
        }
        .score()
    }

    pub fn values(self) -> ProfileValues {
        let words = self.words as f64;
        let share = |n: usize| (self.words > 0).then(|| n as f64 / words);
        let readable = self.words > 0 && self.sentences > 0;
        let readability = self.readability();
        ProfileValues {
            lexical_diversity: (self.diversity_windows > 0).then(|| self.diversity_sum / self.diversity_windows as f64),
            sentence_length: readable.then(|| words / self.sentences as f64),
            reading_ease: readable.then_some(readability.flesch_reading_ease),
            grade: readable.then_some(readability.flesch_kincaid_grade),
            modifiers: share(self.adjectives + self.adverbs),
            adjectives: share(self.adjectives),
            adverbs: share(self.adverbs),
            pauses: share(self.pauses).map(|v| v * 100.0),
            valence: (self.sentences > 0).then(|| self.valence_sum / self.sentences as f64),
        }
    }
}

/// Values for a chart line. Each is absent when the unit has no words to measure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileValues {
    /// Mean type-token ratio of the 50-word windows that end in the unit (MATTR), 0 to 1. Each
    /// window reaches back across earlier sentences and paragraphs of the document, so a short
    /// unit is measured in context. Absent before the document's 50th word.
    pub lexical_diversity: Option<f64>,
    /// Words per sentence.
    pub sentence_length: Option<f64>,
    /// Flesch reading ease: higher reads more easily.
    pub reading_ease: Option<f64>,
    /// Flesch-Kincaid grade level.
    pub grade: Option<f64>,
    /// Share of words that are adjectives or adverbs, as the English Web Treebank tags them most often.
    pub modifiers: Option<f64>,
    pub adjectives: Option<f64>,
    pub adverbs: Option<f64>,
    /// Commas, semicolons, colons, and dashes per 100 words.
    pub pauses: Option<f64>,
    /// Mean VADER compound score of the sentences, from -1 (negative) to 1 (positive).
    pub valence: Option<f64>,
}

/// The 5th and 95th percentiles of each value in 24 published novels, over sentences of five or
/// more words and paragraphs of twenty or more, from `benchmarks/quality/profile_ranges.py`.
/// Fields follow `ProfileValues`.
const SENTENCE_RANGES: [(f64, f64); 9] = [
    (0.713, 0.892),
    (5.0, 50.0),
    (28.699, 111.070),
    (0.5, 20.666),
    (0.0, 0.286),
    (0.0, 0.182),
    (0.0, 0.200),
    (0.0, 23.077),
    (-0.664, 0.796),
];
const PARAGRAPH_RANGES: [(f64, f64); 9] = [
    (0.734, 0.883),
    (8.0, 47.0),
    (33.670, 95.998),
    (2.280, 19.705),
    (0.038, 0.202),
    (0.0, 0.122),
    (0.0, 0.123),
    (2.326, 17.857),
    (-0.421, 0.655),
];

impl ProfileValues {
    fn fields(&mut self) -> [&mut Option<f64>; 9] {
        [
            &mut self.lexical_diversity,
            &mut self.sentence_length,
            &mut self.reading_ease,
            &mut self.grade,
            &mut self.modifiers,
            &mut self.adjectives,
            &mut self.adverbs,
            &mut self.pauses,
            &mut self.valence,
        ]
    }

    /// Each value placed between 0 and 1 on a fixed range: the middle nine tenths of the
    /// sentences or paragraphs of 24 published novels, clamped. Sections and documents use the
    /// paragraph ranges. A fixed range keeps a line steady while the text around it changes.
    pub fn normalized(mut self, grain: Grain) -> Self {
        let ranges = if grain == Grain::Sentence { &SENTENCE_RANGES } else { &PARAGRAPH_RANGES };
        for (value, &(low, high)) in self.fields().into_iter().zip(ranges) {
            *value = value.map(|v| ((v - low) / (high - low)).clamp(0.0, 1.0));
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProfilePoint {
    /// Byte range in the document's source.
    pub span: Span,
    /// Index of the first paragraph in the unit.
    pub paragraph: usize,
    /// Index of the sentence within that paragraph, for sentence points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<usize>,
    /// The heading the unit falls under, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
    pub totals: ProfileTotals,
    pub values: ProfileValues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Modifier {
    Adjective,
    Adverb,
    Other,
}

fn modifiers() -> &'static HashMap<&'static str, Modifier> {
    static LIST: OnceLock<HashMap<&'static str, Modifier>> = OnceLock::new();
    LIST.get_or_init(|| {
        include_str!("../../data/modifiers.tsv")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .map(|(word, kind)| {
                let kind = match kind {
                    "ADJ" => Modifier::Adjective,
                    "ADV" => Modifier::Adverb,
                    _ => Modifier::Other,
                };
                (word, kind)
            })
            .collect()
    })
}

fn modifier(word: &str, not_adverbs: &crate::lexicon::WordSet) -> Modifier {
    if let Some(&kind) = modifiers().get(word) {
        return kind;
    }
    if !word.chars().all(char::is_alphabetic) {
        Modifier::Other
    } else if word.len() > 4 && word.ends_with("ly") && !not_adverbs.contains(word) {
        Modifier::Adverb
    } else if word.len() > 5 && ADJECTIVE_ENDINGS.iter().any(|ending| word.ends_with(ending)) {
        Modifier::Adjective
    } else {
        Modifier::Other
    }
}

fn pauses(text: &str) -> usize {
    let mut count = 0;
    let mut hyphens = 0;
    for c in text.chars() {
        if c == '-' {
            hyphens += 1;
            continue;
        }
        count += usize::from(hyphens >= 2) + usize::from(matches!(c, ',' | ';' | ':' | '—' | '–'));
        hyphens = 0;
    }
    count + usize::from(hyphens >= 2)
}

fn sentence_totals(doc: &Document, s: &Sentence, lex: &crate::Lexicons) -> ProfileTotals {
    let readability = ReadabilityTotals::of(std::iter::once(s), &doc.prose, |word| doc.syllables(word));
    let mut totals = ProfileTotals {
        words: readability.words,
        sentences: readability.sentences,
        syllables: readability.syllables,
        letters: readability.letters,
        complex: readability.complex,
        pauses: pauses(s.span.slice(&doc.prose)),
        valence_sum: super::valence::sentence(s.span.slice(&doc.prose)),
        ..ProfileTotals::default()
    };
    for word in &s.words {
        match modifier(&word.lower, &lex.not_adverbs) {
            Modifier::Adjective => totals.adjectives += 1,
            Modifier::Adverb => totals.adverbs += 1,
            Modifier::Other => {}
        }
    }
    totals
}

/// Style values of each sentence, paragraph, section, or the whole document, in order.
pub fn profile(doc: &Document, grain: Grain, lex: &crate::Lexicons) -> Vec<ProfilePoint> {
    let mut points: Vec<ProfilePoint> = Vec::new();
    let mut window: std::collections::VecDeque<&str> = std::collections::VecDeque::new();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (index, p) in doc.paragraphs.iter().enumerate() {
        for (number, s) in p.sentences.iter().enumerate() {
            let mut totals = sentence_totals(doc, s, lex);
            for word in &s.words {
                window.push_back(&word.lower);
                *counts.entry(&word.lower).or_default() += 1;
                if window.len() > DIVERSITY_WINDOW {
                    let gone = window.pop_front().expect("window is full");
                    let left = counts.get_mut(gone).expect("counted on entry");
                    *left -= 1;
                    if *left == 0 {
                        counts.remove(gone);
                    }
                }
                if window.len() == DIVERSITY_WINDOW {
                    totals.diversity_sum += counts.len() as f64 / DIVERSITY_WINDOW as f64;
                    totals.diversity_windows += 1;
                }
            }
            let joins = match grain {
                Grain::Sentence => false,
                Grain::Paragraph => number > 0,
                Grain::Section => points.last().is_some_and(|last| last.section == p.section),
                Grain::Document => !points.is_empty(),
            };
            match points.last_mut() {
                Some(last) if joins => {
                    last.totals = last.totals.merge(totals);
                    last.span.end = s.span.end;
                }
                _ => points.push(ProfilePoint {
                    span: s.span,
                    paragraph: index,
                    sentence: (grain == Grain::Sentence).then_some(number),
                    section: p.section,
                    totals,
                    values: ProfileValues::default(),
                }),
            }
        }
    }
    for point in &mut points {
        point.values = point.totals.values();
        if grain == Grain::Paragraph {
            point.span = doc.paragraphs[point.paragraph].span;
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, Lexicons};

    fn doc(text: &str) -> Document {
        Document::mechanical("a", text, Format::Plain)
    }

    #[test]
    fn merged_totals_match_the_larger_unit() {
        let text = "The old house stood quietly, alone; its windows were dark. Rain fell -- softly -- on the roof.\n\n\
                    She ran. The beautiful garden was useless now, and the careful gardener had gone.\n\n"
            .repeat(6);
        let d = doc(&text);
        let lex = Lexicons::shared();
        let sentences = profile(&d, Grain::Sentence, &lex);
        let paragraphs = profile(&d, Grain::Paragraph, &lex);
        let whole = profile(&d, Grain::Document, &lex);
        assert_eq!((sentences.len(), paragraphs.len(), whole.len()), (24, 12, 1));
        let merge = |points: &[ProfilePoint]| points.iter().fold(ProfileTotals::default(), |a, p| a.merge(p.totals));
        let (a, b, c) = (merge(&sentences), merge(&paragraphs), whole[0].totals);
        assert_eq!(
            (a.words, a.adjectives, a.pauses, a.diversity_windows),
            (c.words, c.adjectives, c.pauses, c.diversity_windows)
        );
        assert_eq!((b.words, b.syllables, b.adverbs), (c.words, c.syllables, c.adverbs));
        assert!((a.diversity_sum - c.diversity_sum).abs() < 1e-9);
        assert_eq!(paragraphs[1].span, d.paragraphs[1].span);
    }

    #[test]
    fn values_follow_the_existing_measures() {
        let text = "It was a bright cold day in April, and the clocks were striking thirteen. \
                    Winston Smith slipped quickly through the glass doors, though not quickly enough. "
            .repeat(10);
        let d = doc(&text);
        let lex = Lexicons::shared();
        let whole = profile(&d, Grain::Document, &lex)[0].values;
        let reference = crate::analysis::readability::document(&d);
        assert!((whole.reading_ease.unwrap() - reference.flesch_reading_ease).abs() < 1e-9);
        let words: Vec<&str> = d.words().map(|w| w.lower.as_str()).collect();
        let mattr = crate::analysis::diversity::diversity(&words, DIVERSITY_WINDOW).mattr;
        assert!((whole.lexical_diversity.unwrap() - mattr).abs() < 1e-9);
        assert_eq!(profile(&doc("Too short to measure."), Grain::Document, &lex)[0].values.lexical_diversity, None);
    }

    #[test]
    fn modifiers_and_pauses_are_counted() {
        let lex = Lexicons::shared();
        let found =
            profile(&doc("The tall man spoke softly, then left -- quietly; he was glorious."), Grain::Sentence, &lex);
        let t = found[0].totals;
        assert_eq!((t.adjectives, t.adverbs, t.pauses), (2, 3, 3));
        assert_eq!(pauses("a—b–c--d---e"), 4);
        assert_eq!(modifier("family", &lex.not_adverbs), Modifier::Other);
    }

    #[test]
    fn normalized_values_clamp_to_the_novel_ranges() {
        let values =
            ProfileValues { sentence_length: Some(8.0), pauses: Some(100.0), grade: None, ..Default::default() };
        let scaled = values.normalized(Grain::Paragraph);
        assert_eq!((scaled.sentence_length, scaled.pauses, scaled.grade), (Some(0.0), Some(1.0), None));
        let middle = ProfileValues { sentence_length: Some(27.5), ..Default::default() }.normalized(Grain::Sentence);
        assert!((middle.sentence_length.unwrap() - 0.5).abs() < 1e-12);
    }
}
