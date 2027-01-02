//! Narrative Graph's English part-of-speech tags for one sentence, for rules that need to know how a
//! word is used: an `-ly` word that is an adjective or a name is no adverb, and a word that agrees
//! with nothing because it is a noun ("this vow") is no verb. Without the `graph` feature
//! there are no tags and the rules decide as before.

use crate::SentenceRef;
use crate::span::Span;
#[cfg(feature = "graph")]
use narrative_graph::pos::Upos;

/// Token spans are sentence-relative so a scan can resume after its paragraph moves.
pub(crate) struct Tags(#[cfg(feature = "graph")] Vec<Token>);

#[cfg(feature = "graph")]
struct Token {
    span: Span,
    tag: Upos,
    /// `that`, `which` or `who`, which may open a relative clause whose verb agrees with what came before.
    relative: bool,
}

#[cfg(feature = "graph")]
impl Tags {
    pub(crate) fn of(prose: &str, sentence: SentenceRef<'_>) -> Self {
        use narrative_graph::pos::PosTagging;
        use narrative_graph::{NarrativeGraphError, WordBoundaries};

        let text = sentence.span.slice(prose);
        let spans = match WordBoundaries::new(text, sentence.words.boundaries(sentence.span.start))
            .and_then(|input| input.tag_without_features("en"))
        {
            Ok(PosTagging::Tagged { spans, .. }) => spans,
            Ok(_) | Err(NarrativeGraphError::TextTooLong { .. }) => return Self(Vec::new()),
            Err(error) => panic!("invalid sentence input for part-of-speech tagging ({error})"),
        };
        let token = |t: narrative_graph::pos::PosSpan| {
            let span = Span::new(t.start, t.end);
            let word = span.slice(text);
            let relative = ["that", "which", "who"].iter().any(|r| word.eq_ignore_ascii_case(r));
            Token { span, tag: t.upos, relative }
        };
        Self(spans.into_iter().map(token).collect())
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.0.capacity() * size_of::<Token>()
    }

    /// Whether the tagger read the token spanning exactly `span` as something other than an adverb.
    pub(crate) fn not_adverb(&self, base: usize, span: Span) -> bool {
        self.index(base, span).is_some_and(|i| self.0[i].tag != Upos::Adv)
    }

    /// Whether the tagger read the token spanning exactly `span` as something other than a verb, after a word
    /// that cannot be its subject: "this vow", "one look", "of light", "setting sail". Where a subject may
    /// precede it ("the boy flirt", "the restaurants that attracts them") an agreement error misleads the tagger
    /// as much as the rule, so it says nothing and the rule decides.
    pub(crate) fn not_verb(&self, base: usize, span: Span) -> bool {
        let Some(i) = self.index(base, span) else { return false };
        let after_non_subject = i.checked_sub(1).is_some_and(|j| {
            let previous = &self.0[j];
            !previous.relative && matches!(previous.tag, Upos::Det | Upos::Num | Upos::Adp | Upos::Adj | Upos::Verb)
        });
        after_non_subject && !matches!(self.0[i].tag, Upos::Verb | Upos::Aux)
    }

    fn index(&self, base: usize, span: Span) -> Option<usize> {
        let span = Span::new(span.start.checked_sub(base)?, span.end - base);
        let i = self.0.partition_point(|token| token.span.start < span.start);
        self.0.get(i).is_some_and(|token| token.span == span).then_some(i)
    }
}

#[cfg(not(feature = "graph"))]
impl Tags {
    pub(crate) fn of(_prose: &str, _sentence: SentenceRef<'_>) -> Self {
        Self()
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        0
    }

    pub(crate) fn not_adverb(&self, _base: usize, _span: Span) -> bool {
        false
    }

    pub(crate) fn not_verb(&self, _base: usize, _span: Span) -> bool {
        false
    }
}

#[cfg(all(test, feature = "graph"))]
mod tests {
    use super::*;
    use crate::{Document, Format};

    #[test]
    fn sentence_boundaries_preserve_full_tags_inside_a_later_paragraph() {
        use narrative_graph::pos::{PosTagging, tag};

        let text = "Zoë’s well‑known cousin can’t remember who called.";
        let doc = Document::mechanical("t", format!("Élodie left.\n\nShe waited. {text}"), Format::Plain);
        let sentence = doc.sentence(&doc.paragraphs[1], 1);
        let PosTagging::Tagged { spans, .. } = tag(text, "en").unwrap() else { panic!("English tagger unavailable") };
        let tags = Tags::of(&doc.prose, sentence);
        assert_eq!(tags.0.len(), spans.len());
        for (actual, expected) in tags.0.iter().zip(spans) {
            assert_eq!((actual.span, actual.tag), (Span::new(expected.start, expected.end), expected.upos));
        }
    }

    #[test]
    fn tags_follow_the_sentence_when_an_earlier_paragraph_changes() {
        let text = "A kindly star twinkled above.";
        let before = Document::mechanical("t", format!("Élodie waited.\n\n{text}"), Format::Plain);
        let tags = Tags::of(&before.prose, before.sentences().next_back().unwrap());
        let after = Document::mechanical("t", format!("He left.\n\n{text}"), Format::Plain);
        let sentence = after.sentences().next_back().unwrap();
        let kindly = sentence.words.at(1).span;
        assert!(tags.not_adverb(sentence.span.start, kindly));
        assert!(tags.not_verb(sentence.span.start, kindly));
        assert!(!tags.not_adverb(sentence.span.start, Span::new(kindly.start, kindly.end - 1)));
    }
}
