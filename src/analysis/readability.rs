use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::stats::readability::Readability;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SectionReadability {
    pub title: String,
    pub scores: Readability,
}

pub fn document(doc: &Document) -> Readability {
    doc.readability_totals().score()
}

pub fn sections(doc: &Document) -> Vec<SectionReadability> {
    let mut groups: Vec<(Option<usize>, crate::stats::readability::ReadabilityTotals)> = Vec::new();
    for p in &doc.paragraphs {
        match groups.last_mut() {
            Some((sec, totals)) if *sec == p.section => *totals = totals.merge(doc.paragraph_readability(p)),
            _ => groups.push((p.section, doc.paragraph_readability(p))),
        }
    }
    groups
        .into_iter()
        .map(|(sec, list)| SectionReadability { title: doc.section_title(sec).to_string(), scores: list.score() })
        .collect()
}

/// McLaughlin's 30-sentence SMOG sample, reusing the document's word spans.
/// Returns no grade for fewer than 30 complete sentences.
pub fn smog(doc: &Document) -> Option<f64> {
    let eligible: Vec<_> = doc
        .sentences()
        .filter(|sentence| {
            !sentence.words.is_empty()
                && sentence
                    .span
                    .slice(&doc.prose)
                    .trim_end_matches(['"', '\'', '’', '”', ')', ']'])
                    .ends_with(['.', '!', '?'])
        })
        .collect();
    if eligible.len() < 30 {
        return None;
    }
    let middle = (eligible.len() - 10) / 2;
    let polysyllables = eligible[..10]
        .iter()
        .chain(&eligible[middle..middle + 10])
        .chain(&eligible[eligible.len() - 10..])
        .flat_map(|sentence| &sentence.words)
        .filter(|word| doc.syllables(word) >= 3)
        .count();
    Some(1.043 * (polysyllables as f64).sqrt() + 3.1291)
}
