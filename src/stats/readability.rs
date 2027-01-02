use std::sync::OnceLock;

use foldhash::HashSet;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::text::{normalize, syllables, tokenize};
use crate::{SentenceRef, Span, WordRef};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Readability {
    pub flesch_reading_ease: f64,
    pub flesch_kincaid_grade: f64,
    pub gunning_fog: f64,
    pub coleman_liau: f64,
    pub automated_readability: f64,
    pub words: usize,
    pub sentences: usize,
}

pub fn score<'a>(sentences: impl Iterator<Item = SentenceRef<'a>>, source: &str) -> Readability {
    ReadabilityTotals::of(sentences, source, |w| syllables::count(w.span.slice(source))).score()
}

pub fn score_cached<'a>(sentences: impl Iterator<Item = SentenceRef<'a>>, doc: &crate::Document) -> Readability {
    ReadabilityTotals::of(sentences, doc.readable(), |w| doc.syllables(w)).score()
}

/// Additive denominators. Combine only totals from the same counting method.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadabilityTotals {
    pub words: usize,
    pub sentences: usize,
    pub syllables: usize,
    /// Fog numerator. BluePencil excludes initial capitals and words containing an ASCII hyphen.
    pub complex: usize,
    /// Alphanumerics under BluePencil conventions, alphabetic characters under Lens conventions.
    pub letters: usize,
}

impl ReadabilityTotals {
    pub(crate) fn of<'a>(
        sentences: impl Iterator<Item = SentenceRef<'a>>,
        source: &str,
        syllable_count: impl Fn(WordRef<'a>) -> usize,
    ) -> Self {
        let (mut words, mut sents, mut syll, mut complex, mut letters) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for s in sentences {
            sents += 1;
            for w in s.words {
                let text = w.span.slice(source);
                let n = syllable_count(w);
                words += 1;
                syll += n;
                letters += text.chars().filter(|c| c.is_alphanumeric()).count();
                if n >= 3 && !text.contains('-') && !text.starts_with(char::is_uppercase) {
                    complex += 1;
                }
            }
        }
        Self { words, sentences: sents, syllables: syll, complex, letters }
    }

    pub(crate) fn lens(text: &str, sentences: usize, english: bool) -> (Self, DifficultWords, Vec<usize>) {
        Self::lens_from_words(text, sentences, english, tokenize::alphabetic_words(text))
    }

    pub(crate) fn lens_from_words(
        text: &str,
        sentences: usize,
        english: bool,
        words: impl Iterator<Item = Span>,
    ) -> (Self, DifficultWords, Vec<usize>) {
        let mut totals = Self { sentences, ..Self::default() };
        let mut difficult = DifficultWords::default();
        let mut polysyllables = Vec::new();
        let mut previous = 0;
        for span in words {
            let word = span.slice(text);
            totals.words += 1;
            totals.letters += word.chars().filter(|c| c.is_alphabetic()).count();
            if !english {
                continue;
            }
            let n = syllables::lens_count(&normalize::visible(word));
            totals.syllables += n;
            if n >= 3 {
                totals.complex += 1;
                polysyllables.push(span.start);
            }
            let terminal = text[previous..span.start].contains(['.', '!', '?', '…']);
            difficult.observe(word, previous == 0, terminal);
            previous = span.end;
        }
        difficult.ends_sentence = english && text[previous..].contains(['.', '!', '?', '…']);
        (totals, difficult, polysyllables)
    }

    pub fn merge(mut self, other: Self) -> Self {
        self.words += other.words;
        self.sentences += other.sentences;
        self.syllables += other.syllables;
        self.complex += other.complex;
        self.letters += other.letters;
        self
    }

    pub(crate) fn subtract(&mut self, other: Self) {
        self.words -= other.words;
        self.sentences -= other.sentences;
        self.syllables -= other.syllables;
        self.complex -= other.complex;
        self.letters -= other.letters;
    }

    pub fn score(self) -> Readability {
        let Self { words, sentences: sents, syllables: syll, complex, letters } = self;
        if words == 0 || sents == 0 {
            return Readability::default();
        }
        let (w, s) = (words as f64, sents as f64);
        let wps = w / s;
        let spw = syll as f64 / w;
        let l = letters as f64 / w * 100.0;
        let sp = s / w * 100.0;
        Readability {
            flesch_reading_ease: 206.835 - 1.015 * wps - 84.6 * spw,
            flesch_kincaid_grade: 0.39 * wps + 11.8 * spw - 15.59,
            gunning_fog: 0.4 * (wps + 100.0 * complex as f64 / w),
            coleman_liau: 0.0588 * l - 0.296 * sp - 15.8,
            automated_readability: 4.71 * (letters as f64 / w) + 0.5 * wps - 21.43,
            words,
            sentences: sents,
        }
    }

    /// Dale–Chall score using the difficult-word count for these denominators.
    pub fn dale_chall(self, difficult: usize) -> Option<f64> {
        if self.words == 0 || self.sentences == 0 {
            return None;
        }
        let percent = difficult as f64 / self.words as f64 * 100.0;
        let raw = 0.1579 * percent + 0.0496 * (self.words as f64 / self.sentences as f64);
        Some(if percent > 5.0 { raw + 3.6365 } else { raw })
    }
}

fn familiar(word: &str) -> bool {
    static LIST: OnceLock<HashSet<&str>> = OnceLock::new();
    let list = LIST.get_or_init(|| include_str!("../../data/dale_chall_1995.txt").lines().collect());
    if list.contains(word) {
        return true;
    }
    let base = word.strip_suffix("'s").or_else(|| word.strip_suffix("s'")).unwrap_or(word);
    if base != word && list.contains(base) {
        return true;
    }
    ["ies", "es", "s", "ied", "ed", "d", "ing", "ier", "er", "r", "iest", "est", "st"].iter().any(|&suffix| {
        let Some(stem) = base.strip_suffix(suffix) else { return false };
        match suffix {
            "ies" | "ied" | "ier" | "iest" => list.contains(format!("{stem}y").as_str()),
            "ing" | "ed" | "er" | "est" => {
                let mut chars = stem.chars().rev();
                list.contains(stem)
                    || list.contains(format!("{stem}e").as_str())
                    || matches!((chars.next(), chars.next()), (Some(a), Some(b)) if a == b
                        && list.contains(&stem[..stem.len() - a.len_utf8()]))
            }
            _ => list.contains(stem),
        }
    })
}

/// A capitalized first word can become a proper noun when the preceding paragraph changes.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DifficultWords {
    pub(crate) count: usize,
    pub(crate) initial_capital: bool,
    pub(crate) ends_sentence: bool,
}

impl DifficultWords {
    fn observe(&mut self, word: &str, first: bool, terminal: bool) {
        let capital = word.starts_with(char::is_uppercase);
        if (!capital || first || terminal) && !familiar(&normalize::fold(word)) {
            self.count += 1;
            self.initial_capital |= first && capital && !terminal;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflections_and_noninitial_proper_names_stay_familiar() {
        for word in ["dogs", "walked", "houses", "walking", "stopped", "bigger", "dog's", "tries", "making"] {
            assert!(familiar(word), "{word}");
        }
        assert!(!familiar("quorvexes"));
        let (_, names, _) = ReadabilityTotals::lens("The dog saw Quorvex and Zyxwv at home.", 1, true);
        assert_eq!(names.count, 0);
        let (_, initial, _) = ReadabilityTotals::lens("Quorvex saw the dog.", 1, true);
        assert!(initial.initial_capital && initial.ends_sentence);
        assert_eq!(initial.count, 1);
    }

    #[test]
    fn dale_chall_adjustment_starts_above_five_percent() {
        let totals = ReadabilityTotals { words: 100, sentences: 10, ..Default::default() };
        for difficult in [4, 5, 6] {
            let expected = 0.1579 * difficult as f64 + 0.496 + if difficult > 5 { 3.6365 } else { 0.0 };
            assert!((totals.dale_chall(difficult).unwrap() - expected).abs() < 1e-10);
        }
        assert_eq!(ReadabilityTotals::default().dale_chall(0), None);
    }
}
