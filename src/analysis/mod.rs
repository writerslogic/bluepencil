pub mod adverbs;
pub(crate) mod agreement;
pub mod arc;
pub mod cast;
pub mod cliches;
pub mod counts;
pub mod dialogue;
pub mod dialogue_tags;
pub mod diff;
pub mod distribution;
pub mod diversity;
pub(crate) mod drift;
pub mod echoes;
pub mod filter_words;
pub mod frequency;
pub mod grammar;
pub mod habits;
pub mod hapax;
#[cfg(feature = "harper")]
pub mod harper;
pub mod hedges;
pub mod languages;
pub mod mixups;
pub mod nominalization;
pub mod numerals;
pub mod outline;
pub mod overuse;
pub mod passive;
pub(crate) mod pos;
pub mod pov;
pub mod profile;
pub mod readability;
pub mod repetition;
pub mod rhythm;
pub mod spelling;
pub mod starters;
pub mod style;
pub mod stylometry;
pub mod tense;
pub mod tics;
pub mod valence;

use foldhash::{HashMap, HashMapExt};
use schemars::JsonSchema;
use serde::Serialize;

use crate::span::Span;

/// A located observation a writer may want to act on.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Finding {
    pub rule: &'static str,
    pub message: String,
    pub span: Span,
}

/// Adds up the counts of equal entries, most frequent first and then by name.
pub fn ranked<'a>(entries: impl IntoIterator<Item = (&'a str, usize)>) -> Vec<(String, usize)> {
    let mut counts = HashMap::<&str, usize>::new();
    for (entry, count) in entries {
        *counts.entry(entry).or_default() += count;
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    ranked.into_iter().map(|(entry, count)| (entry.to_owned(), count)).collect()
}

/// Groups findings by message, most frequent first.
pub fn tally(findings: &[Finding]) -> Vec<(String, usize)> {
    ranked(findings.iter().map(|finding| (finding.message.as_str(), 1)))
}
