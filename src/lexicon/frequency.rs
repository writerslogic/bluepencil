use foldhash::HashMap;

/// Words, Zipf scores in hundredths and membership bits for the English and Lens lists.
static TABLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/frequency.bin"));

/// Baseline English usage: the bundled table, or rates the caller collected from elsewhere.
#[derive(Debug, Clone, Default)]
pub struct EnglishFrequency {
    custom: Option<HashMap<String, f64>>,
}

impl EnglishFrequency {
    pub(crate) fn zipf(&self, word: &str) -> Option<f64> {
        match &self.custom {
            Some(rates) => rates.get(word).map(|rate| rate.log10() + 3.0),
            None => bundled(word),
        }
    }

    /// Occurrences of a lowercase word per million words of general English.
    pub fn per_million(&self, word: &str) -> Option<f64> {
        match &self.custom {
            Some(rates) => rates.get(word).copied(),
            None => bundled(word).map(|zipf| 10_f64.powf(zipf - 3.0)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.custom.as_ref().is_some_and(HashMap::is_empty)
    }
}

/// Collects `(word, per million)` pairs to use in place of the bundled table.
impl FromIterator<(String, f64)> for EnglishFrequency {
    fn from_iter<I: IntoIterator<Item = (String, f64)>>(rates: I) -> Self {
        Self { custom: Some(rates.into_iter().collect()) }
    }
}

fn bundled(word: &str) -> Option<f64> {
    score(word, 1)
}

pub(crate) fn lens(word: &str) -> Option<f64> {
    score(word, 2)
}

fn hundredths(digits: &[u8]) -> u16 {
    u16::from(digits[0]) * 32 + u16::from(digits[1])
}

fn score(word: &str, list: u8) -> Option<f64> {
    let digits = crate::text::table::find(TABLE, 3, word)?;
    (digits[2] & list != 0).then(|| f64::from(hundredths(digits)) / 100.0)
}

/// Trie terminals store the offset of the corresponding row in the shared frequency table.
pub(crate) fn entry(offset: usize) -> (&'static str, u16) {
    let row = &TABLE[offset..];
    let end = row.iter().position(|&b| b < b'!').expect("compiled frequency row");
    let word = std::str::from_utf8(&row[..end]).expect("compiled word");
    (word, hundredths(&row[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_additions_and_exclusions_leave_the_baseline_unchanged() {
        for line in include_str!("../../data/lens-frequency.tsv").lines().filter(|line| !line.starts_with('#')) {
            let (word, zipf) = line.split_once('\t').unwrap();
            let zipf = zipf.parse::<f64>().unwrap();
            assert_eq!(bundled(word).is_some(), zipf == 0.0, "{word}");
            assert_eq!(lens(word), (zipf != 0.0).then_some(zipf), "{word}");
        }
    }

    #[test]
    fn bundled_scores_match_the_source_table() {
        let frequency = EnglishFrequency::default();
        let mut rows = 0;
        for line in include_str!("../../data/english_frequency.tsv").lines().filter(|line| !line.starts_with('#')) {
            let (word, zipf) = line.split_once('\t').unwrap();
            assert_eq!(frequency.zipf(word), Some(zipf.parse().unwrap()), "{word}");
            rows += 1;
        }
        assert_eq!(rows, 50_000);
        assert_eq!(bundled("zorbnak"), None);
        let the = frequency.per_million("the").unwrap();
        assert!((50_000.0..60_000.0).contains(&the), "{the}");
    }

    #[test]
    fn custom_rates_replace_the_bundled_scores() {
        let frequency = EnglishFrequency::from_iter([("quiet".to_owned(), 100.0)]);
        assert_eq!(frequency.zipf("quiet"), Some(5.0));
        assert_eq!(frequency.per_million("quiet"), Some(100.0));
        assert_eq!(frequency.zipf("the"), None);
    }
}
