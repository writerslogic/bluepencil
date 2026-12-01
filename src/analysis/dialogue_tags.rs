use schemars::JsonSchema;
use serde::Serialize;

use crate::document::{Document, Word};
use crate::lexicon::Lexicons;
use crate::span::Span;

/// How many words on either side of a line of dialogue count as "attached" to it.
const WINDOW: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TagKind {
    /// `said`/`asked` and their inflections.
    Plain,
    /// A more expressive verb standing in for `said` ("exclaimed", "snapped").
    Showy,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Attribution {
    pub dialogue: Span,
    pub tag: Option<Span>,
    pub kind: Option<TagKind>,
    /// Whether the tag is qualified by an adverb ("she said softly").
    pub adverb: bool,
    pub speaker: Option<String>,
}

/// Measures nearby tag verbs and adverbs. Speaker identity comes exclusively from
/// cached Narrative Graph evidence; no local coreference or identity inference runs here.
pub fn attributions(doc: &Document, lex: &Lexicons) -> Vec<Attribution> {
    let mut out = Vec::new();
    #[cfg(feature = "graph")]
    let speakers: std::collections::HashMap<Span, _> = doc
        .graph
        .iter()
        .flat_map(|graph| &graph.dialogue.lines)
        .flat_map(|line| line.spoken_spans.iter().map(move |&[a, b]| (Span::new(a, b), &line.speaker)))
        .collect();
    for p in &doc.paragraphs {
        let first = doc.dialogue.partition_point(|dialogue| dialogue.start < p.span.start);
        let dialogue = doc.dialogue[first..].iter().take_while(|dialogue| dialogue.end <= p.span.end);
        if dialogue.clone().next().is_none() {
            continue;
        }
        let words: Vec<&Word> = p.sentences.iter().flat_map(|s| &s.words).collect();
        for dlg in dialogue {
            #[allow(unused_mut)]
            let mut attribution = attribution_for(*dlg, &words, lex);
            #[cfg(feature = "graph")]
            if let Some(speaker) = speakers.get(dlg) {
                attribution.speaker = (*speaker).clone();
            } else if doc.format == crate::Format::Fountain
                && let Some(graph) = &doc.graph
            {
                attribution.speaker = graph
                    .dialogue
                    .lines
                    .iter()
                    .find(|line| line.spoken_spans.iter().any(|&[start, end]| start <= dlg.start && end >= dlg.end))
                    .and_then(|line| line.speaker.clone());
            }
            out.push(attribution);
        }
    }
    out
}

fn attribution_for(dialogue: Span, words: &[&Word], lex: &Lexicons) -> Attribution {
    let after_start = words.partition_point(|w| w.span.start < dialogue.end);
    let before_end = words.partition_point(|w| w.span.end <= dialogue.start);
    let after: Vec<usize> = (after_start..words.len().min(after_start + WINDOW + 1)).collect();
    let before: Vec<usize> = (before_end.saturating_sub(WINDOW + 1)..before_end).rev().collect();

    for candidates in [&after, &before] {
        for (rank, &i) in candidates.iter().take(WINDOW).enumerate() {
            let w = words[i];
            let kind = if lex.dialogue_tags.contains(&w.lower) {
                Some(TagKind::Plain)
            } else if lex.said_bookisms.contains(&w.lower) {
                Some(TagKind::Showy)
            } else {
                None
            };
            let Some(kind) = kind else { continue };

            let adverb = candidates
                .get(rank + 1)
                .map(|&j| words[j])
                .is_some_and(|next| next.lower.ends_with("ly") && !lex.not_adverbs.contains(&next.lower));

            return Attribution { dialogue, tag: Some(w.span), kind: Some(kind), adverb, speaker: None };
        }
    }
    Attribution { dialogue, tag: None, kind: None, adverb: false, speaker: None }
}

#[cfg(all(test, feature = "graph"))]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(text: &str) -> Document {
        Document::parse("test.md".to_string(), text.to_string(), Format::Markdown)
    }

    #[test]
    fn finds_a_plain_tag_after_the_quote() {
        let lex = Lexicons::default();
        let d = doc("\"Hello,\" said Mara.");
        let a = attributions(&d, &lex);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].kind, Some(TagKind::Plain));
        assert_eq!(a[0].speaker.as_deref(), Some("mara"));
        assert!(!a[0].adverb);
    }

    #[test]
    fn finds_a_showy_tag_before_the_quote() {
        let lex = Lexicons::default();
        let d = doc("Elsewhere, Mara laughed. Mara snapped, \"Enough.\"");
        let a = attributions(&d, &lex);
        assert_eq!(a[0].kind, Some(TagKind::Showy));
        assert_eq!(a[0].speaker.as_deref(), Some("mara"));
    }

    #[test]
    fn flags_an_adverb_modified_plain_tag() {
        let lex = Lexicons::default();
        let d = doc("\"Hello,\" she said softly.");
        let a = attributions(&d, &lex);
        assert_eq!(a[0].kind, Some(TagKind::Plain));
        assert!(a[0].adverb);
    }

    #[test]
    fn reports_no_tag_when_none_is_nearby() {
        let lex = Lexicons::default();
        let d = doc("\"Hello.\" The room was silent for a long while afterward.");
        let a = attributions(&d, &lex);
        assert!(a[0].tag.is_none());
        assert!(a[0].speaker.is_none());
    }

    #[test]
    fn keeps_dialogue_and_tags_in_their_own_paragraphs() {
        let lex = Lexicons::default();
        let d = doc("Mara snapped.\n\n\"Enough.\"\n\n\"Wait,\" she said softly.\n\nThe door closed.");
        let a = attributions(&d, &lex);
        assert_eq!(a.len(), 2);
        assert!(a[0].tag.is_none());
        assert_eq!(a[1].kind, Some(TagKind::Plain));
        assert!(a[1].adverb);
    }
}
