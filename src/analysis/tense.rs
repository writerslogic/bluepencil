use schemars::JsonSchema;
use serde::Serialize;

use super::Finding;
use super::drift::{DriftStream, MIN_DOMINANCE, MIN_SENTENCES, Signal};
use crate::document::Document;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tense {
    Past,
    Present,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TenseResult {
    pub dominant: Tense,
    pub past_sentences: usize,
    pub present_sentences: usize,
    pub findings: Vec<Finding>,
}

pub(crate) fn signal(word: &str) -> Option<usize> {
    match word {
        "was" | "were" | "had" | "did" => Some(0),
        "is" | "are" | "am" | "does" | "has" | "have" => Some(1),
        _ => (word.len() > 3 && word.ends_with("ed")).then_some(0),
    }
}

/// Runs of classified narration sentences that differ from the dominant tense.
pub fn tense(doc: &Document, run: usize) -> TenseResult {
    let mut scan = DriftStream::new(Signal::Tense, run, MIN_SENTENCES, MIN_DOMINANCE);
    let mut findings = Vec::new();
    while !scan.advance(doc, 4096, &mut findings) {}
    let [past_sentences, present_sentences, _] = scan.counts();
    let dominant = [Tense::Past, Tense::Present][scan.dominant()];
    TenseResult { dominant, past_sentences, present_sentences, findings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(text: &str) -> Document {
        Document::parse("test.md".to_string(), text.to_string(), Format::Markdown)
    }

    #[test]
    fn finds_no_drift_in_consistent_past_tense() {
        let d = doc("She walked home. She opened the door. She was tired.");
        let r = tense(&d, 2);
        assert_eq!(r.dominant, Tense::Past);
        assert!(r.findings.is_empty());
    }

    #[test]
    fn flags_a_present_tense_run_in_a_past_tense_document() {
        let past = "She walked home yesterday. She opened the door then. ".repeat(5);
        let d = doc(&format!("{past}She is happy now. She is glad now. {past}"));
        let r = tense(&d, 2);
        assert_eq!(r.dominant, Tense::Past);
        assert!(r.findings.iter().any(|f| f.rule == "tense-drift"));
    }

    #[test]
    fn ignores_dialogue_when_classifying() {
        let d = doc("She walked home. \"I am happy,\" she said. She opened the door.");
        let r = tense(&d, 2);
        assert_eq!(r.dominant, Tense::Past);
        assert!(r.findings.is_empty());
    }
}
