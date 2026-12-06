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
    let spoken: Vec<(Span, &Option<String>)> = {
        let mut spoken: Vec<_> = doc
            .graph
            .iter()
            .flat_map(|graph| &graph.dialogue.lines)
            .flat_map(|line| line.spoken_spans.iter().map(move |&[a, b]| (Span::new(a, b), &line.speaker)))
            .collect();
        spoken.sort_by_key(|(span, _)| *span);
        spoken
    };
    for &dialogue in &doc.dialogue {
        #[allow(unused_mut)]
        let Some(mut attribution) = nearby(doc, dialogue, lex) else { continue };
        #[cfg(feature = "graph")]
        {
            let at = spoken.partition_point(|(span, _)| span.start <= dialogue.start);
            let found = spoken[..at]
                .iter()
                .rev()
                .take_while(|(span, _)| span.start == dialogue.start)
                .find(|(span, _)| *span == dialogue)
                .or_else(|| {
                    (doc.format == crate::Format::Fountain)
                        .then(|| spoken[..at].last())
                        .flatten()
                        .filter(|(span, _)| span.contains(dialogue))
                });
            if let Some((_, speaker)) = found {
                attribution.speaker = (*speaker).clone();
            }
        }
        out.push(attribution);
    }
    out
}

pub(crate) fn nearby(doc: &Document, dialogue: Span, lex: &Lexicons) -> Option<Attribution> {
    let index = doc.paragraphs.partition_point(|p| p.span.start <= dialogue.start).checked_sub(1)?;
    let p = &doc.paragraphs[index];
    if !p.span.contains(dialogue) {
        return None;
    }
    let first = p.sentences.partition_point(|s| s.span.end <= dialogue.end);
    let last = p.sentences.partition_point(|s| s.span.start < dialogue.start);
    let after = p.sentences[first..].iter().flat_map(|s| {
        let start = s.words.partition_point(|w| w.span.start < dialogue.end);
        s.words[start..].iter()
    });
    let before = p.sentences[..last].iter().rev().flat_map(|s| {
        let end = s.words.partition_point(|w| w.span.end <= dialogue.start);
        s.words[..end].iter().rev()
    });
    let hit = tag_near(after, lex).or_else(|| tag_near(before, lex));
    Some(Attribution {
        dialogue,
        tag: hit.map(|(span, _, _)| span),
        kind: hit.map(|(_, kind, _)| kind),
        adverb: hit.is_some_and(|(_, _, adverb)| adverb),
        speaker: None,
    })
}

fn tag_near<'a>(candidates: impl Iterator<Item = &'a Word>, lex: &Lexicons) -> Option<(Span, TagKind, bool)> {
    let mut candidates = candidates.peekable();
    for _ in 0..WINDOW {
        let w = candidates.next()?;
        let kind = if lex.dialogue_tags.contains(&w.lower) {
            TagKind::Plain
        } else if lex.said_bookisms.contains(&w.lower) {
            TagKind::Showy
        } else {
            continue;
        };
        let adverb =
            candidates.peek().is_some_and(|next| next.lower.ends_with("ly") && !lex.not_adverbs.contains(&next.lower));
        return Some((w.span, kind, adverb));
    }
    None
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
