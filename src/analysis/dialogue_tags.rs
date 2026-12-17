use schemars::JsonSchema;
use serde::Serialize;

use crate::document::{Document, Paragraph, Word};
use crate::lexicon::{Lexicons, Start, TagRegister};
use crate::span::Span;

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
    let mut out = Vec::new();
    #[cfg(feature = "graph")]
    let spoken: Vec<(Span, &Option<String>, Option<f32>)> = {
        let mut spoken: Vec<_> = doc
            .graph
            .iter()
            .flat_map(|graph| &graph.dialogue.lines)
            .flat_map(|line| {
                line.spoken_spans.iter().map(move |&[a, b]| (Span::new(a, b), &line.speaker, line.confidence))
            })
            .chain(doc.part_speakers.iter().map(|(span, speaker, confidence)| (*span, speaker, *confidence)))
            .collect();
        spoken.sort_by_key(|(span, ..)| *span);
        spoken
    };
    for &dialogue in &doc.dialogue {
        #[allow(unused_mut)]
        let Some(mut attribution) = nearby(doc, dialogue, lex) else { continue };
        #[cfg(feature = "graph")]
        {
            let at = spoken.partition_point(|(span, ..)| span.start <= dialogue.start);
            let found = spoken[..at]
                .iter()
                .rev()
                .take_while(|(span, ..)| span.start == dialogue.start)
                .find(|(span, ..)| *span == dialogue)
                .or_else(|| {
                    (doc.format == crate::Format::Fountain)
                        .then(|| spoken[..at].last())
                        .flatten()
                        .filter(|(span, ..)| span.contains(dialogue))
                });
            if let Some((_, speaker, confidence)) = found {
                attribution.speaker = (*speaker).clone();
                attribution.speaker_confidence = *confidence;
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
    let tag = tag_after(doc, p, dialogue, lex).or_else(|| tag_before(doc, p, dialogue, lex));
    Some(Attribution {
        dialogue,
        tag: tag.as_ref().map(|tag| tag.span),
        kind: tag.as_ref().map(|tag| tag.kind),
        adverb: tag.is_some_and(|tag| tag.adverb),
        speaker: None,
        speaker_confidence: None,
    })
}

struct Tag {
    span: Span,
    kind: TagKind,
    adverb: bool,
}

fn quote_mark(c: char) -> bool {
    matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '«' | '»')
}

fn adverb(word: &Word, lex: &Lexicons) -> bool {
    word.lower.ends_with("ly") && !lex.not_adverbs.contains(&word.lower)
}

/// Whether the first word from `end` on is an adverb about the tag that ended there. After a comma
/// it may open a phrase instead: "he said, gently shaking her".
fn qualified(doc: &Document, words: &[Word], end: usize, lex: &Lexicons) -> bool {
    let at = words.partition_point(|w| w.span.start < end);
    let Some(word) = words.get(at).filter(|word| adverb(word, lex)) else { return false };
    match doc.prose[end..word.span.start].trim() {
        "" => true,
        "," => words.get(at + 1).is_none_or(|next| !doc.prose[word.span.end..next.span.start].trim().is_empty()),
        _ => false,
    }
}

/// `the`, `her`, and other words that make the next one a noun or begin a verb's object.
fn determiner(word: &Word) -> bool {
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

fn subject_pronoun(word: &Word) -> bool {
    matches!(word.lower.as_str(), "he" | "she" | "it" | "we" | "they" | "you")
}

/// "“…,” and he frowned" and "“…,” with a grin" start something other than a tag.
fn joins(word: &Word) -> bool {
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
    let first = p.sentences.partition_point(|s| s.span.end <= dialogue.end);
    let mut words = p.sentences[first..].iter().flat_map(|s| {
        let start = s.words.partition_point(|w| w.span.start < dialogue.end);
        (start..s.words.len()).map(move |i| (s, i))
    });
    let spoken = doc.prose[..dialogue.end].trim_end_matches(quote_mark);
    let comma = spoken.ends_with(',');
    let stopped = spoken.ends_with('.') && !spoken.ends_with("...");
    let mut previous: Option<&Word> = None;
    let mut adjacent = !stopped;
    let mut at = dialogue.end;
    for used in 0..WINDOW {
        let (sentence, i) = words.next()?;
        let word = &sentence.words[i];
        let gap = doc.prose[at..word.span.start].trim_start_matches(quote_mark);
        adjacent &= gap.chars().all(char::is_whitespace);
        // "“Why?” He snapped the lid." starts a sentence of its own.
        if used == 0 && !comma && doc.text(word.span).starts_with(char::is_uppercase) {
            adjacent &= !(subject_pronoun(word) || determiner(word));
        }
        let nominal = previous.is_some_and(determiner);
        let takes_object = |end: usize| {
            used > 0
                && sentence.words[i..].iter().find(|w| w.span.start >= end).is_some_and(|object| {
                    (determiner(object) || matches!(object.lower.as_str(), "it" | "him" | "them" | "me" | "us"))
                        && doc.prose[end..object.span.start].chars().all(char::is_whitespace)
                })
        };
        let found = |span: Span, kind: TagKind| {
            Some(Tag { span, kind, adverb: qualified(doc, &sentence.words, span.end, lex) })
        };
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
    let last = p.sentences.partition_point(|s| s.span.start < dialogue.start);
    let words = p.sentences[..last].iter().rev().flat_map(|s| {
        let end = s.words.partition_point(|w| w.span.end <= dialogue.start);
        (0..end).rev().map(move |i| (s, i))
    });
    for (sentence, i) in words.take(WINDOW) {
        let lead_in = |end: usize| {
            let gap =
                doc.prose.get(end..dialogue.start)?.trim_end_matches(|c: char| quote_mark(c) || c.is_whitespace());
            let between = gap.strip_suffix([',', ':'])?.trim();
            let qualified =
                sentence.words[i..].iter().find(|w| w.span.start >= end).filter(|w| w.span.end <= dialogue.start);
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
                let qualified = || qualified(doc, &sentence.words, hit.span.end, lex);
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
        for (index, sentence) in p.sentences.iter().enumerate() {
            let words = &sentence.words;
            for i in 1..words.len() {
                let Some(hit) = lex.tags.thought.match_at(Start::new(&doc.prose, sentence, i)) else { continue };
                let subject = &words[i - 1];
                let named = doc.text(subject.span).starts_with(char::is_uppercase);
                let tail = doc.prose[hit.span.end..sentence.span.end].trim_start();
                // "They had their orders, I suppose, and left" hedges; it attributes nothing.
                let aside = matches!(subject.lower.as_str(), "i" | "you" | "we" | "they")
                    && !(words[i].lower.ends_with("ed") || lex.irregular_participles.contains(&words[i].lower));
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
                    && match doc.prose[words[i - 2].span.end..subject.span.start].trim() {
                        "?" | "!" => true,
                        "," => independent(&words[..i - 1]),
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
fn independent(words: &[Word]) -> bool {
    let opener = words[0].lower.as_str();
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
        && words.iter().any(|w| {
            super::tense::signal(&w.lower).is_some()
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
