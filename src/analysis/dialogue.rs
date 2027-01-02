use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Paragraph};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
pub struct DialogueRatio {
    pub dialogue_words: usize,
    pub narration_words: usize,
    pub ratio: f64,
}

impl DialogueRatio {
    pub fn new(dialogue_words: usize, narration_words: usize) -> Self {
        let total = dialogue_words + narration_words;
        let ratio = if total == 0 { 0.0 } else { dialogue_words as f64 / total as f64 };
        Self { dialogue_words, narration_words, ratio }
    }

    pub fn merge(self, o: Self) -> Self {
        Self::new(self.dialogue_words + o.dialogue_words, self.narration_words + o.narration_words)
    }
}

pub fn ratio(doc: &Document) -> DialogueRatio {
    of(doc, &doc.paragraphs)
}

pub fn by_section(doc: &Document) -> Vec<(String, DialogueRatio)> {
    doc.sections().map(|(section, run)| (doc.section_title(section).to_string(), of(doc, run))).collect()
}

pub(crate) fn of(doc: &Document, paragraphs: &[Paragraph]) -> DialogueRatio {
    let words: usize = paragraphs.iter().map(Paragraph::word_count).sum();
    let spoken = paragraphs.iter().flat_map(|p| doc.words_in(p)).filter(|w| doc.in_dialogue(w.span)).count();
    DialogueRatio::new(spoken, words - spoken)
}
