//! Narrative Graph's English part-of-speech tags for one sentence, for rules that need to know how a
//! word is used: an `-ly` word that is an adjective or a name is no adverb, and a word that agrees
//! with nothing because it is a noun ("this vow") is no verb. Without the `graph` feature
//! there are no tags and the rules decide as before.

use crate::document::Sentence;
use crate::span::Span;
#[cfg(feature = "graph")]
use narrative_graph::pos::Upos;

/// A sentence's tokens and their tags, in order.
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
    pub(crate) fn of(prose: &str, sentence: &Sentence) -> Self {
        use narrative_graph::pos::{PosTagging, tag};
        let base = sentence.span.start;
        let spans = match tag(sentence.span.slice(prose), "en") {
            Ok(PosTagging::Tagged { spans, .. }) => spans,
            _ => Vec::new(),
        };
        let token = |t: narrative_graph::pos::PosSpan| {
            let span = Span::new(base + t.start, base + t.end);
            let word = span.slice(prose);
            let relative = ["that", "which", "who"].iter().any(|r| word.eq_ignore_ascii_case(r));
            Token { span, tag: t.upos, relative }
        };
        Self(spans.into_iter().map(token).collect())
    }

    /// Whether the tagger read the token spanning exactly `span` as something other than an adverb.
    pub(crate) fn not_adverb(&self, span: Span) -> bool {
        self.at(span).is_some_and(|tag| tag != Upos::Adv)
    }

    /// Whether the tagger read the token spanning exactly `span` as something other than a verb, after a word
    /// that cannot be its subject: "this vow", "one look", "of light", "setting sail". Where a subject may
    /// precede it ("the boy flirt", "the restaurants that attracts them") an agreement error misleads the tagger
    /// as much as the rule, so it says nothing and the rule decides.
    pub(crate) fn not_verb(&self, span: Span) -> bool {
        let Some(i) = self.index(span) else { return false };
        let after_non_subject = i.checked_sub(1).is_some_and(|j| {
            let previous = &self.0[j];
            !previous.relative && matches!(previous.tag, Upos::Det | Upos::Num | Upos::Adp | Upos::Adj | Upos::Verb)
        });
        after_non_subject && !matches!(self.0[i].tag, Upos::Verb | Upos::Aux)
    }

    fn at(&self, span: Span) -> Option<Upos> {
        self.index(span).map(|i| self.0[i].tag)
    }

    fn index(&self, span: Span) -> Option<usize> {
        let i = self.0.partition_point(|token| token.span.start < span.start);
        self.0.get(i).is_some_and(|token| token.span == span).then_some(i)
    }
}

#[cfg(not(feature = "graph"))]
impl Tags {
    pub(crate) fn of(_prose: &str, _sentence: &Sentence) -> Self {
        Self()
    }

    pub(crate) fn not_adverb(&self, _span: Span) -> bool {
        false
    }

    pub(crate) fn not_verb(&self, _span: Span) -> bool {
        false
    }
}
