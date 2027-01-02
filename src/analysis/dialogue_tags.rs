use schemars::JsonSchema;
use serde::Serialize;

use crate::lexicon::{Lexicons, Start, TagRegister};
use crate::{Document, Paragraph, Span, WordRef, Words};

/// How many words on either side of a line of dialogue count as "attached" to it.
const WINDOW: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TagKind {
    /// A speech verb: `said`, `asked`, `added`, `whispered`.
    Plain,
    /// A said-bookism, or a verb from a register the caller asked to flag.
    Showy,
    /// The quotation is thought rather than spoken ("she wondered").
    Thought,
    /// An action punctuated as a tag ("“Fine,” she shrugged").
    Beat,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Attribution {
    pub dialogue: Span,
    /// Enclosing turn including any interruptions.
    pub turn: Span,
    /// Exact source tag retained independently from the mechanical tag verb.
    pub reporting: Option<Span>,
    /// Whether the reader used a supplied speaker correction.
    pub supplied: bool,
    pub tag: Option<Span>,
    pub kind: Option<TagKind>,
    /// Whether the tag is qualified by an adverb ("she said softly").
    pub adverb: bool,
    pub speaker: Option<String>,
    /// The chance, from 0 to 1, that `speaker` is right, where Narrative Graph measured it.
    pub speaker_confidence: Option<f32>,
}

/// Measures nearby tag verbs and adverbs. Speaker identity comes exclusively from
/// cached Narrative Graph evidence; no local coreference or identity inference runs here.
pub fn attributions(doc: &Document, lex: &Lexicons) -> Vec<Attribution> {
    attributions_in(doc, lex, Span::new(0, doc.prose.len()))
}

#[cfg(feature = "graph")]
fn attributed(mut found: Attribution, piece: &crate::graph_input::Piece) -> Attribution {
    found.turn = piece.turn;
    found.reporting = piece.tag;
    found.speaker = piece.speaker.as_deref().map(str::to_owned);
    found.speaker_confidence = piece.confidence;
    found.supplied = piece.supplied;
    found
}

pub(crate) fn attributions_in(doc: &Document, lex: &Lexicons, range: Span) -> Vec<Attribution> {
    let spoken = doc.dialogue_in(range);
    if spoken.is_empty() {
        return Vec::new();
    }
    #[cfg(feature = "graph")]
    if doc.format != crate::Format::Fountain && !doc.pieces.is_empty() {
        // Nested quotes are ordered by start, but only their merged speech intervals have sorted ends.
        let first = doc.pieces.partition_point(|p| p.span.start < spoken[0].start);
        let end = doc.pieces.partition_point(|p| p.span.start < range.end);
        let mut found = Vec::with_capacity(end - first);
        for piece in &doc.pieces[first..end] {
            if piece.span.end > range.start {
                found.push(attributed(nearby(doc, piece.span, lex), piece));
            }
        }
        return found;
    }
    spoken
        .iter()
        .map(|&dialogue| {
            let found = nearby(doc, dialogue, lex);
            #[cfg(feature = "graph")]
            if doc.format == crate::Format::Fountain {
                let at = doc.pieces.partition_point(|p| p.span.start <= dialogue.start);
                if let Some(piece) =
                    at.checked_sub(1).and_then(|i| doc.pieces.get(i)).filter(|p| p.span.contains(dialogue))
                {
                    return attributed(found, piece);
                }
            }
            found
        })
        .collect()
}

pub(crate) fn nearby(doc: &Document, dialogue: Span, lex: &Lexicons) -> Attribution {
    let first = doc.paragraphs.partition_point(|p| p.span.end <= dialogue.start);
    let last = doc.paragraphs.partition_point(|p| p.span.end < dialogue.end);
    let tag = doc
        .paragraphs
        .get(last)
        .filter(|p| p.span.start < dialogue.end)
        .and_then(|p| tag_after(doc, p, dialogue, lex))
        .or_else(|| {
            doc.paragraphs
                .get(first)
                .filter(|p| p.span.start <= dialogue.start)
                .and_then(|p| tag_before(doc, p, dialogue, lex))
        })
        .filter(|tag| !doc.overlaps_dialogue(tag.span));
    Attribution {
        dialogue,
        turn: dialogue,
        reporting: None,
        supplied: false,
        tag: tag.as_ref().map(|tag| tag.span),
        kind: tag.as_ref().map(|tag| tag.kind),
        adverb: tag.is_some_and(|tag| tag.adverb),
        speaker: None,
        speaker_confidence: None,
    }
}

#[cfg(feature = "graph")]
#[derive(Default)]
pub(crate) struct Clarity {
    recent: std::collections::VecDeque<(usize, std::sync::Arc<str>)>,
    run: usize,
}

#[cfg(feature = "graph")]
impl Clarity {
    fn pieces(doc: &Document, index: usize) -> &[crate::graph_input::Piece] {
        let Some(p) = doc.paragraphs.get(index) else { return &[] };
        let from = doc.pieces.partition_point(|s| s.span.start < p.span.start);
        let to = doc.pieces.partition_point(|s| s.span.start < p.span.end);
        &doc.pieces[from..to]
    }

    fn bare(doc: &Document, index: usize) -> Option<Span> {
        let [piece] = Self::pieces(doc, index) else { return None };
        let p = &doc.paragraphs[index];
        if piece.speaker.is_some() || piece.tag.is_some() || !p.span.contains(piece.turn) {
            return None;
        }
        let prose = &doc.prose;
        let outside = |s: &str| s.chars().all(|c| c.is_whitespace() || quote_mark(c));
        (outside(&prose[p.span.start..piece.span.start]) && outside(&prose[piece.span.end..p.span.end]))
            .then_some(piece.turn)
    }

    pub(crate) fn observe(&mut self, doc: &Document, index: usize, out: &mut Vec<crate::Finding>) {
        while self.recent.front().is_some_and(|(at, _)| index - at >= 20) {
            self.recent.pop_front();
        }
        for piece in Self::pieces(doc, index) {
            if let Some(id) = &piece.speaker {
                self.recent.push_back((index, id.clone()));
            }
        }
        let Some(span) = Self::bare(doc, index) else {
            self.run = 0;
            return;
        };
        self.run += 1;
        let message = if index == 0 && (doc.paragraphs.len() == 1 || Self::bare(doc, 1).is_some()) {
            "The scene opens without a clear speaker."
        } else if self.run == 5
            && self.recent.iter().map(|(_, id)| id).collect::<std::collections::BTreeSet<_>>().len() >= 3
        {
            "Five lines have no clear speaker and at least three people have spoken recently."
        } else {
            return;
        };
        out.push(crate::Finding { rule: "unclear-speaker", message: message.into(), span });
    }
}

struct Tag {
    span: Span,
    kind: TagKind,
    adverb: bool,
}

fn quote_mark(c: char) -> bool {
    matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '«' | '»')
}

fn adverb(word: WordRef<'_>, lex: &Lexicons) -> bool {
    word.lower.ends_with("ly") && !lex.not_adverbs.contains(word.lower)
}

/// Whether the first word from `end` on is an adverb about the tag that ended there. After a comma
/// it may open a phrase instead: "he said, gently shaking her".
fn qualified(doc: &Document, words: Words<'_>, end: usize, lex: &Lexicons) -> bool {
    let at = words.partition_point(|w| w.span.start < end);
    let Some(word) = words.get(at).filter(|&word| adverb(word, lex)) else { return false };
    match doc.prose[end..word.span.start].trim() {
        "" => true,
        "," => words.get(at + 1).is_none_or(|next| !doc.prose[word.span.end..next.span.start].trim().is_empty()),
        _ => false,
    }
}

/// `the`, `her`, and other words that make the next one a noun or begin a verb's object.
fn determiner(word: WordRef<'_>) -> bool {
    matches!(
        word.lower.as_str(),
        "a" | "an"
            | "the"
            | "this"
            | "that"
            | "these"
            | "those"
            | "my"
            | "your"
            | "his"
            | "her"
            | "its"
            | "our"
            | "their"
    ) || word.lower.ends_with("'s")
}

fn subject_pronoun(word: WordRef<'_>) -> bool {
    matches!(word.lower.as_str(), "he" | "she" | "it" | "we" | "they" | "you")
}

/// "“…,” and he frowned" and "“…,” with a grin" start something other than a tag.
fn joins(word: WordRef<'_>) -> bool {
    matches!(
        word.lower.as_str(),
        "and"
            | "but"
            | "or"
            | "then"
            | "with"
            | "in"
            | "at"
            | "to"
            | "of"
            | "for"
            | "from"
            | "by"
            | "on"
            | "as"
            | "till"
            | "until"
            | "when"
            | "while"
            | "after"
            | "before"
            | "which"
            | "that"
    )
}

/// Speech verbs double as ordinary ones ("snapped the lid", "returned the book"), so beyond
/// `said` and `asked` a tag must sit directly beside the quotation: at most a short subject apart,
/// in the same sentence, and without an object of its own.
fn tag_after(doc: &Document, p: &Paragraph, dialogue: Span, lex: &Lexicons) -> Option<Tag> {
    let first = p.sentence_partition_point(|s| s.end <= dialogue.end);
    let mut words = doc.sentences_in(p).skip(first).flat_map(|s| {
        let start = s.words.partition_point(|w| w.span.start < dialogue.end);
        (start..s.words.len()).map(move |i| (s, i))
    });
    let spoken = doc.prose[..dialogue.end].trim_end_matches(quote_mark);
    let comma = spoken.ends_with(',');
    let stopped = spoken.ends_with('.') && !spoken.ends_with("...");
    let mut previous = None;
    let mut adjacent = !stopped;
    let mut at = dialogue.end;
    for used in 0..WINDOW {
        let (sentence, i) = words.next()?;
        let word = sentence.words.at(i);
        let gap = doc.prose[at..word.span.start].trim_start_matches(quote_mark);
        adjacent &= gap.chars().all(char::is_whitespace);
        // "“Why?” He snapped the lid." starts a sentence of its own.
        if used == 0 && !comma && doc.text(word.span).starts_with(char::is_uppercase) {
            adjacent &= !(subject_pronoun(word) || determiner(word));
        }
        let nominal = previous.is_some_and(determiner);
        let takes_object = |end: usize| {
            used > 0
                && sentence.words.slice(i..).find(|w| w.span.start >= end).is_some_and(|object| {
                    (determiner(object) || matches!(object.lower.as_str(), "it" | "him" | "them" | "me" | "us"))
                        && doc.prose[end..object.span.start].chars().all(char::is_whitespace)
                })
        };
        let found =
            |span: Span, kind: TagKind| Some(Tag { span, kind, adverb: qualified(doc, sentence.words, span.end, lex) });
        let start = Start::new(&doc.prose, sentence, i);
        if adjacent && !nominal {
            if comma && let Some(hit) = lex.tags.beats.match_at(start) {
                return found(hit.span, TagKind::Beat);
            }
            if let Some(hit) = lex.tags.bookism_at(start)
                && !takes_object(hit.span.end)
            {
                return found(hit.span, TagKind::Showy);
            }
        }
        if let Some((hit, register)) = lex.tags.speech_at(start)
            && (register == TagRegister::Core || adjacent && !nominal && !takes_object(hit.span.end))
        {
            return found(hit.span, if lex.tags.is_flagged(register) { TagKind::Showy } else { TagKind::Plain });
        }
        if adjacent
            && !nominal
            && let Some(hit) = lex.tags.thought.match_at(start)
        {
            return found(hit.span, TagKind::Thought);
        }
        adjacent &= !joins(word);
        previous = Some(word);
        at = word.span.end;
    }
    None
}

fn tag_before(doc: &Document, p: &Paragraph, dialogue: Span, lex: &Lexicons) -> Option<Tag> {
    let last = p.sentence_partition_point(|s| s.start < dialogue.start);
    let words = doc.sentences_in(p).take(last).rev().flat_map(|s| {
        let end = s.words.partition_point(|w| w.span.end <= dialogue.start);
        (0..end).rev().map(move |i| (s, i))
    });
    for (sentence, i) in words.take(WINDOW) {
        let lead_in = |end: usize| {
            let gap =
                doc.prose.get(end..dialogue.start)?.trim_end_matches(|c: char| quote_mark(c) || c.is_whitespace());
            let between = gap.strip_suffix([',', ':'])?.trim();
            let qualified =
                sentence.words.slice(i..).find(|w| w.span.start >= end).filter(|w| w.span.end <= dialogue.start);
            (between.is_empty() || qualified.is_some_and(|w| adverb(w, lex) && doc.text(w.span) == between))
                .then_some(!between.is_empty())
        };
        let start = Start::new(&doc.prose, sentence, i);
        if let Some(hit) = lex.tags.bookism_at(start)
            && let Some(adverb) = lead_in(hit.span.end)
        {
            return Some(Tag { span: hit.span, kind: TagKind::Showy, adverb });
        }
        if let Some((hit, register)) = lex.tags.speech_at(start) {
            let adjacent = lead_in(hit.span.end);
            if adjacent.is_some() || register == TagRegister::Core {
                let qualified = || qualified(doc, sentence.words, hit.span.end, lex);
                let kind = if lex.tags.is_flagged(register) { TagKind::Showy } else { TagKind::Plain };
                return Some(Tag { span: hit.span, kind, adverb: adjacent.unwrap_or_else(qualified) });
            }
        }
        if let Some(hit) = lex.tags.thought.match_at(start)
            && let Some(adverb) = lead_in(hit.span.end)
        {
            return Some(Tag { span: hit.span, kind: TagKind::Thought, adverb });
        }
    }
    None
}

/// Thought tags outside quotation marks: "What now, she wondered." Each span covers the verb.
pub fn unquoted_thoughts(doc: &Document, lex: &Lexicons) -> Vec<Span> {
    let mut out = Vec::new();
    for p in &doc.paragraphs {
        for (index, sentence) in doc.sentences_in(p).enumerate() {
            let words = sentence.words;
            for i in 1..words.len() {
                let Some(hit) = lex.tags.thought.match_at(Start::new(&doc.prose, sentence, i)) else { continue };
                let subject = words.at(i - 1);
                let verb = words.at(i).lower;
                let named = doc.text(subject.span).starts_with(char::is_uppercase);
                let tail = doc.prose[hit.span.end..sentence.span.end].trim_start();
                // "They had their orders, I suppose, and left" hedges; it attributes nothing.
                let aside = matches!(subject.lower.as_str(), "i" | "you" | "we" | "they")
                    && !(verb.ends_with("ed") || lex.irregular_participles.contains(verb));
                if aside
                    || !(subject_pronoun(subject) || subject.lower.as_str() == "i" || named)
                    || !(tail.is_empty() || tail.starts_with(['.', ',', ';', '!', '?', '—']))
                    || p.quoted_at(hit.span.start)
                {
                    continue;
                }
                // "Why would he lie? she wondered." splits before its lowercase subject.
                let continued = i == 1 && index > 0 && !doc.text(subject.span).starts_with(char::is_uppercase);
                let clause = i > 1
                    && match doc.prose[words.at(i - 2).span.end..subject.span.start].trim() {
                        "?" | "!" => true,
                        "," => independent(words.slice(..i - 1)),
                        _ => false,
                    };
                if continued || clause {
                    out.push(hit.span);
                }
            }
        }
    }
    out
}

/// Whether the words before ", she thought" can stand as a thought of their own.
fn independent(mut words: Words<'_>) -> bool {
    let opener = words.at(0).lower.as_str();
    if matches!(opener, "what" | "why" | "how" | "who" | "where") {
        return true;
    }
    let dependent = matches!(
        opener,
        "when"
            | "while"
            | "if"
            | "as"
            | "after"
            | "before"
            | "since"
            | "once"
            | "until"
            | "because"
            | "although"
            | "though"
            | "in"
            | "on"
            | "at"
            | "for"
            | "from"
            | "with"
            | "by"
            | "to"
            | "and"
            | "but"
    );
    !dependent
        && words.any(|w| {
            super::tense::signal(w.lower).is_some()
                || matches!(w.lower.as_str(), "will" | "would" | "can" | "could" | "should" | "must" | "might" | "may")
        })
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
    fn an_adverb_about_what_follows_the_tag_is_not_the_tags() {
        for (text, expected) in [
            ("\"Hey,\" I said, gently shaking her shoulder.", false),
            ("\"Stop!\" she shouts, suddenly furious.", false),
            ("When he said \"Exactly\" it was more often an introduction.", false),
            ("\"Hey,\" I said, softly.", true),
            ("\"Hey,\" I said, softly, and left.", true),
        ] {
            let a = attributions(&doc(text), &Lexicons::default());
            assert_eq!(a[0].adverb, expected, "{text}: {a:?}");
        }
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

    fn kinds(text: &str) -> Vec<Option<TagKind>> {
        attributions(&doc(text), &Lexicons::default()).iter().map(|a| a.kind).collect()
    }

    #[test]
    fn bookisms_count_only_beside_a_quotation() {
        use TagKind::{Plain, Showy};
        for (text, expected) in [
            ("“Get out,” he barked.", Some(Showy)),
            ("“Get out!” barked the sergeant.", Some(Showy)),
            ("He snapped angrily, “Get out.”", Some(Showy)),
            ("“Get out.” The dog barked.", None),
            ("“Get out!” He snapped the lid shut.", None),
            ("“Get out!” Mara snapped the lid shut.", None),
            ("The fire spat. “Get out.”", None),
            ("“Get out,” he said, and the dog barked.", Some(Plain)),
            ("“Get out,” he said with a bark.", Some(Plain)),
            ("“Is this yours?” Mara returned the book.", None),
            ("“Get out,” Mara called out.", Some(Plain)),
        ] {
            assert_eq!(kinds(text), [expected], "{text}");
        }
    }

    #[test]
    fn actions_are_beats_only_after_a_comma_in_the_quotation() {
        assert_eq!(kinds("“Fine,” she shrugged."), [Some(TagKind::Beat)]);
        assert_eq!(kinds("\"Fine,\" Mara smiled at him."), [Some(TagKind::Beat)]);
        assert_eq!(kinds("“Fine.” She shrugged."), [None]);
        assert_eq!(kinds("“Fine!” she shrugged."), [None]);
        assert_eq!(kinds("“Fine,” she said. She shrugged."), [Some(TagKind::Plain)]);
        assert_eq!(kinds("“Fine,” with a warm smile."), [None]);
        assert_eq!(kinds("“Fine,” and he frowned again."), [None]);
    }

    #[test]
    fn chosen_registers_are_flagged() {
        let d = doc("“Wait,” she whispered. “Please,” he begged.");
        let mut lex = Lexicons::default();
        let showy =
            |lex: &Lexicons| attributions(&d, lex).iter().map(|a| a.kind == Some(TagKind::Showy)).collect::<Vec<_>>();
        assert_eq!(showy(&lex), [false, false]);
        lex.tags.flag(&[TagRegister::Emotion]);
        assert_eq!(showy(&lex), [false, true]);
        lex.tags.flag(&[TagRegister::Delivery, TagRegister::Emotion]);
        assert_eq!(showy(&lex), [true, true]);
        let mild = doc("“It is over,” he announced.");
        assert_eq!(attributions(&mild, &lex)[0].kind, Some(TagKind::Showy));
        lex.tags.mild_bookisms = false;
        assert_eq!(attributions(&mild, &lex)[0].kind, Some(TagKind::Plain));
    }

    #[test]
    fn thoughts_are_attributed_with_or_without_quotation_marks() {
        assert_eq!(kinds("“What now?” she wondered."), [Some(TagKind::Thought)]);
        let lex = Lexicons::default();
        let found = |text: &str| {
            let d = doc(text);
            unquoted_thoughts(&d, &lex).iter().map(|&s| d.text(s).to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(found("What now, she wondered."), ["wondered"]);
        assert_eq!(found("He was lying, I thought."), ["thought"]);
        assert_eq!(found("He was lying, Mara thought."), ["thought"]);
        assert_eq!(found("Why would he lie? she wondered."), ["wondered"]);
        assert!(found("They had their orders, I suppose, and left.").is_empty());
        assert!(found("When he left, she wondered.").is_empty());
        assert!(found("Later that night, she wondered.").is_empty());
        assert!(found("She thought about the river.").is_empty());
    }
}
