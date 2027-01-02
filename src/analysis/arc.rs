use schemars::JsonSchema;
use serde::Serialize;

use super::{dialogue, style};
use crate::Diagnostic;
use crate::document::{Document, Paragraph};
use crate::lexicon::Lexicons;
use crate::stats::per_thousand;

/// A section's pacing profile: the density signals a reader would feel as rhythm, not just
/// a length. Two chapters can share a word count and read completely differently.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SectionArc {
    pub section: String,
    pub words: usize,
    pub dialogue_ratio: f64,
    pub sentence_words_mean: f64,
    pub adverbs: usize,
    pub adverbs_per_1k: f64,
    pub passive: usize,
    pub passive_per_1k: f64,
}

/// The manuscript's pacing shape, one row per section (chapter, if you use headings for
/// them). Unlike a whole-document `report`, this shows where the rhythm changes: a slow,
/// adverb-heavy stretch between two brisk, dialogue-driven ones is invisible in an
/// aggregate but obvious chapter by chapter.
pub fn arc(doc: &Document, lex: &Lexicons) -> Vec<SectionArc> {
    let mask = 1 << Diagnostic::Adverbs as u8 | 1 << Diagnostic::Passive as u8;
    let mut facts = style::WordFacts::default();
    doc.sections()
        .map(|(section, paragraphs)| {
            let words = paragraphs.iter().map(Paragraph::word_count).sum();
            let sentences: usize = paragraphs.iter().map(Paragraph::sentence_count).sum();
            let (mut adverbs, mut passive) = (0, 0);
            for p in paragraphs {
                let findings = style::find_paragraph(doc, p, lex, mask, &mut facts);
                let count = findings.iter().filter(|finding| finding.rule == "adverb").count();
                adverbs += count;
                passive += findings.len() - count;
            }
            SectionArc {
                section: doc.section_title(section).to_string(),
                words,
                dialogue_ratio: dialogue::of(doc, paragraphs).ratio,
                sentence_words_mean: if sentences == 0 { 0.0 } else { words as f64 / sentences as f64 },
                adverbs,
                adverbs_per_1k: per_thousand(adverbs, words),
                passive,
                passive_per_1k: per_thousand(passive, words),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(text: &str) -> Document {
        Document::parse("test.md".to_string(), text.to_string(), Format::Markdown)
    }

    #[test]
    #[cfg(feature = "graph")]
    fn splits_profile_by_section() {
        let lex = Lexicons::default();
        let d = doc(
            "# One\n\n\"Go now,\" she said. \"Please.\"\n\n# Two\n\nShe walked slowly and quietly through the long, empty hall.",
        );
        let rows = arc(&d, &lex);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].section, "One");
        assert!(rows[0].dialogue_ratio > 0.5, "chapter one should read as dialogue-heavy: {rows:?}");
        assert_eq!(rows[1].section, "Two");
        assert!(rows[1].adverbs >= 2, "chapter two should flag its adverbs: {rows:?}");
    }

    #[test]
    fn a_document_with_no_headings_is_one_section() {
        let lex = Lexicons::default();
        let d = doc("She walked home. She opened the door.");
        let rows = arc(&d, &lex);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].section, "(untitled)");
        assert_eq!(rows[0].words, 7);
    }
}
