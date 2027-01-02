use std::sync::OnceLock;

use super::{EnglishFrequency, Lexicons, WordSet, embedded};

/// The languages with a bundled list, in file order: the primary subtag of each `@` section of
/// `data/snowball-stopwords.txt`.
const CODES: [&str; 9] = ["es", "fr", "de", "pt", "it", "nl", "sv", "ru", "id"];

/// The bundled stop words of the language whose primary subtag is `primary`, built on first use.
pub fn bundled(primary: &str) -> Option<&'static WordSet> {
    if primary.eq_ignore_ascii_case("zh") {
        static CHINESE: OnceLock<WordSet> = OnceLock::new();
        return Some(CHINESE.get_or_init(|| WordSet::from_list(include_str!("../../data/stopwords-zh.txt").lines())));
    }
    static SETS: [OnceLock<WordSet>; CODES.len()] = [const { OnceLock::new() }; CODES.len()];
    let slot = CODES.iter().position(|code| primary.eq_ignore_ascii_case(code))?;
    Some(SETS[slot].get_or_init(|| {
        let mut sets = embedded::SNOWBALL_STOPWORDS.lines().filter(|line| !line.starts_with('#'));
        let words = sets.by_ref().skip_while(|line| line.strip_prefix('@') != Some(CODES[slot]));
        WordSet::from_list(words.skip(1).take_while(|line| !line.starts_with('@')))
    }))
}

impl Lexicons {
    /// These lexicons for prose in `language`, a BCP 47 tag, when a stop word list is bundled for it. The
    /// language's list replaces the built-in English one and the caller's other stop words stay. Without
    /// English frequencies echoes weigh every word alike.
    pub fn for_language(&self, language: &str) -> Option<Self> {
        let primary = language.split(['-', '_']).next().unwrap_or(language);
        let list = bundled(primary)?;
        let english = &Self::shared().stopwords;
        let mut lex = self.clone();
        lex.stopwords.0.retain(|word| !english.0.contains(word));
        lex.stopwords.0.extend(list.0.iter().cloned());
        lex.english_frequency = EnglishFrequency::from_iter([]);
        lex.elided_stopwords = true;
        Some(lex)
    }
}

/// Whether a stop word list is bundled for `language`.
pub fn has_list(language: &str) -> bool {
    let primary = language.split(['-', '_']).next().unwrap_or(language);
    CODES.iter().any(|code| primary.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_its_own_list() {
        for code in CODES {
            let set = bundled(code).unwrap();
            assert!(set.0.len() > 50, "{code}");
        }
        assert!(bundled("es").unwrap().contains("que") && !bundled("de").unwrap().contains("que"));
        assert!(bundled("de").unwrap().contains("und") && bundled("ru").unwrap().contains("и"));
        assert!(bundled("en").is_none() && bundled("tr").is_none());
    }
}
