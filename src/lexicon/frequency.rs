use std::collections::HashMap;

/// Words with their Zipf scores in hundredths, compiled from `data/english_frequency.tsv`.
static TABLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/frequency.bin"));

/// Baseline English usage: the bundled table, or rates the caller collected from elsewhere.
#[derive(Debug, Clone, Default)]
pub struct EnglishFrequency {
    custom: Option<HashMap<String, f64>>,
}

impl EnglishFrequency {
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
    let digits = crate::text::table::find(TABLE, 2, word)?;
    Some((f64::from(digits[0]) * 32.0 + f64::from(digits[1])) / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_scores_match_the_source_table() {
        let mut rows = 0;
        for line in include_str!("../../data/english_frequency.tsv").lines().filter(|line| !line.starts_with('#')) {
            let (word, zipf) = line.split_once('\t').unwrap();
            assert_eq!(bundled(word), Some(zipf.parse().unwrap()), "{word}");
            rows += 1;
        }
        assert_eq!(rows, 50_000);
        assert_eq!(bundled("zorbnak"), None);
        let the = EnglishFrequency::default().per_million("the").unwrap();
        assert!((50_000.0..60_000.0).contains(&the), "{the}");
    }
}
