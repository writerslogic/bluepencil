use std::sync::OnceLock;

use super::syllable_rules::estimate;
use super::table;
use crate::lexicon::embedded;
use foldhash::HashMap;

/// CMUdict words [`estimate`] miscounts, with their syllable counts.
static DICTIONARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/syllables.bin"));

/// Hand-written counts, which outrank the dictionary.
fn overrides() -> &'static HashMap<&'static str, usize> {
    static MAP: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    MAP.get_or_init(|| {
        embedded::lines(embedded::SYLLABLE_EXCEPTIONS)
            .filter_map(|l| l.split_once('\t'))
            .filter_map(|(w, n)| Some((w, n.trim().parse().ok()?)))
            .collect()
    })
}

fn dictionary(word: &str) -> Option<usize> {
    table::find(DICTIONARY, 1, word).map(|count| count[0].into())
}

/// English syllable count: the override list, then CMUdict, then spelling rules.
pub fn count(word: &str) -> usize {
    let lower = if word.chars().any(char::is_uppercase) {
        std::borrow::Cow::Owned(word.to_lowercase())
    } else {
        std::borrow::Cow::Borrowed(word)
    };
    let lower = lower.as_ref();
    overrides().get(lower).copied().or_else(|| dictionary(lower)).unwrap_or_else(|| estimate(lower))
}

/// Lens counts English syllables only in words with a Latin ASCII letter after lowercasing.
pub fn lens_count(word: &str) -> usize {
    if !word.bytes().any(|b| b.is_ascii_alphabetic())
        && !word.chars().flat_map(char::to_lowercase).any(|c| c.is_ascii_alphabetic())
    {
        return 0;
    }
    if word.contains('’') { count(&word.replace('’', "'")) } else { count(word) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_come_from_overrides_then_the_dictionary_then_spelling() {
        assert!(DICTIONARY.len() > 100_000);
        for (word, n) in [
            ("any", 2),
            ("being", 2),
            ("idea", 3),
            ("whole", 1),
            ("something", 2),
            ("experience", 4),
            ("Business", 2),
            ("window", 2),
            ("fire", 1),
            ("hours", 1),
            ("required", 2),
            ("higher", 2),
            ("flower", 2),
            ("diorama", 4),
            ("chocolate", 3),
            ("blorptang", 2),
            ("", 1),
            ("42", 1),
        ] {
            assert_eq!(count(word), n, "{word}");
        }
        assert_eq!(dictionary("window"), None);
    }

    #[test]
    fn lens_counts_match_dictionary_contractions_and_skip_unpronounced_tokens() {
        assert_eq!(lens_count("wouldn’t"), count("wouldn't"));
        assert_eq!(lens_count("beautiful"), 3);
        for word in ["", "123", "漢字", "كتاب"] {
            assert_eq!(lens_count(word), 0);
        }
    }
}
