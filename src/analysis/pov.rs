use schemars::JsonSchema;
use serde::Serialize;

use super::Finding;
use super::drift::{DriftStream, MIN_DOMINANCE, MIN_SENTENCES, Signal};
use crate::document::Document;

const FIRST: &[&str] = &["i", "me", "my", "mine", "myself", "we", "us", "our", "ours", "ourselves"];
const SECOND: &[&str] = &["you", "your", "yours", "yourself", "yourselves"];
const THIRD: &[&str] = &[
    "he",
    "him",
    "his",
    "himself",
    "she",
    "her",
    "hers",
    "herself",
    "it",
    "its",
    "itself",
    "they",
    "them",
    "their",
    "theirs",
    "themselves",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Pov {
    First,
    Second,
    Third,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PovResult {
    pub dominant: Pov,
    pub first_sentences: usize,
    pub second_sentences: usize,
    pub third_sentences: usize,
    pub findings: Vec<Finding>,
}

pub(crate) fn signal(word: &str) -> Option<usize> {
    [FIRST, SECOND, THIRD].iter().position(|group| group.contains(&word))
}

/// Runs of classified narration sentences that differ from the dominant grammatical person.
pub fn pov(doc: &Document, run: usize) -> PovResult {
    let mut scan = DriftStream::new(Signal::Person, run, MIN_SENTENCES, MIN_DOMINANCE);
    let mut findings = Vec::new();
    while !scan.advance(doc, 4096, &mut findings) {}
    let [first_sentences, second_sentences, third_sentences] = scan.counts();
    let dominant = [Pov::First, Pov::Second, Pov::Third][scan.dominant()];
    PovResult { dominant, first_sentences, second_sentences, third_sentences, findings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(text: &str) -> Document {
        Document::parse("test.md".to_string(), text.to_string(), Format::Markdown)
    }

    #[test]
    fn finds_no_drift_in_consistent_third_person() {
        let d = doc("She walked home. Her keys jingled. She opened the door.");
        let r = pov(&d, 2);
        assert_eq!(r.dominant, Pov::Third);
        assert!(r.findings.is_empty());
    }

    #[test]
    fn flags_a_first_person_run_in_a_third_person_document() {
        let third = "She walked home. Her keys jingled in her pocket. ".repeat(5);
        let d = doc(&format!("{third}I could not believe my eyes. I had never felt so tired. {third}"));
        let r = pov(&d, 2);
        assert_eq!(r.dominant, Pov::Third);
        assert!(r.findings.iter().any(|f| f.rule == "pov-drift"));
    }

    #[test]
    fn a_first_person_narrator_may_describe_other_people() {
        let d = doc("I met Tom at the gate. He wore his coat. He kept his hat on. She waved to him. \
             I followed along. He opened his door. She found her chair. They ate their supper. \
             I left my seat. He lit his pipe. She closed her book.");
        let r = pov(&d, 2);
        assert_eq!(r.dominant, Pov::First);
        assert!(r.third_sentences > r.first_sentences);
        assert!(r.findings.is_empty());
    }

    #[test]
    fn ignores_dialogue_when_classifying() {
        let d = doc("She walked home. \"I am tired,\" she said. She opened the door.");
        let r = pov(&d, 2);
        assert_eq!(r.dominant, Pov::Third);
        assert!(r.findings.is_empty());
    }

    #[test]
    fn does_not_merge_first_and_second_person_into_one_run() {
        let d = doc("She walked home. She opened the door. She put down her bag. \
                     I sat down. You stood up. I watched. You waited. \
                     She closed the window. She folded her coat. She rested.");
        let r = pov(&d, 3);
        assert_eq!(r.dominant, Pov::Third);
        assert!(r.findings.is_empty());
    }
}
