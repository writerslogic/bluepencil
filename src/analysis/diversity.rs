use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Document;
use crate::stats::mattr;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Diversity {
    pub words: usize,
    pub unique: usize,
    pub ttr: f64,
    pub mattr: f64,
    pub window: usize,
}

pub fn diversity(words: &[&str], window: usize) -> Diversity {
    spellings(words.iter().copied(), words.len(), window)
}

fn spellings<'a>(stream: impl Iterator<Item = &'a str>, words: usize, window: usize) -> Diversity {
    let (unique, mattr) = mattr::spellings(stream, words, window);
    Diversity { words, unique, ttr: mattr::ratio(unique, words), mattr, window }
}

/// Measure documents in reading order, keeping windows open across file boundaries.
pub fn documents(docs: &[Document], window: usize) -> Diversity {
    let [doc] = docs else {
        let words = docs.iter().map(Document::word_count).sum();
        let stream = docs.iter().flat_map(Document::words).map(|word| word.lower.as_str());
        return spellings(stream, words, window);
    };
    let words = doc.word_count();
    let unique = doc.unique_word_count();
    let ttr = mattr::ratio(unique, words);
    let mattr = if words <= window || window == 0 {
        ttr
    } else {
        let symbols = doc.paragraphs.iter().flat_map(|p| doc.words_in(p).symbols()).map(|sym| sym as usize);
        mattr::moving(symbols, words, window)
    };
    Diversity { words, unique, ttr, mattr, window }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn windows_across_documents_compare_spellings() {
        let docs = [
            Document::mechanical("one", "Rain fell.", Format::Plain),
            Document::mechanical("two", "Fell softly.", Format::Plain),
        ];
        let result = documents(&docs, 2);
        assert_eq!((result.words, result.unique), (4, 3));
        assert_eq!((result.ttr, result.mattr), (0.75, 5.0 / 6.0));
        for window in [0, 4, 5, usize::MAX] {
            assert_eq!(documents(&docs, window).mattr, 0.75);
            assert_eq!(documents(&[], window).mattr, 0.0);
        }
    }

    #[test]
    fn a_document_with_recycled_symbols_matches_raw_words() {
        let mut doc = Document::mechanical("one", "Dawn fog lifted.\n\nRain fell. Rain fell.", Format::Plain);
        doc.replace(doc.paragraphs[0].span, "Snow.").unwrap();
        let words = ["snow", "rain", "fell", "rain", "fell"];
        for window in [0, 1, 3, 4, 5, 6, usize::MAX] {
            let result = documents(std::slice::from_ref(&doc), window);
            assert_eq!((result.words, result.unique, result.window), (5, 3, window));
            assert_eq!(result.ttr, mattr::ttr(&words));
            assert_eq!(result.mattr, mattr::mattr(&words, window));
        }
    }
}
