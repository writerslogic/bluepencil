use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use foldhash::{HashMap, HashMapExt};
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::{Lexicons, WordSet};
use crate::span::Span;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Echo {
    pub word: String,
    pub first: Span,
    pub second: Span,
    pub distance: usize,
}

/// Words inside name mentions that are usually capitalized within a sentence (names, places).
pub fn proper_nouns(doc: &Document) -> HashSet<&str> {
    #[cfg(feature = "graph")]
    {
        doc.names.iter().map(String::as_str).collect()
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = doc;
        HashSet::new()
    }
}

/// A content word reappearing within `window` words of its previous use, or sooner for a word
/// that is common in English.
pub fn echoes(
    doc: &Document,
    lex: &Lexicons,
    window: usize,
    min_length: usize,
    ignore: &WordSet,
    include_names: bool,
) -> Vec<Echo> {
    let mut state = EchoWindow::new(window, min_length, include_names);
    doc.paragraphs
        .iter()
        .flat_map(|p| {
            p.sentences
                .iter()
                .enumerate()
                .flat_map(move |(sentence, s)| (0..s.words.len()).map(move |word| (p, sentence, word)))
        })
        .filter_map(|(p, sentence, word)| state.observe(doc, lex, ignore, p, sentence, word))
        .collect()
}

/// The share of the window over which readers notice a word return: all of it for distinctive
/// words, less for the commonest ones ("time", "made"), which have to fall close together.
fn salience(lex: &Lexicons, word: &str) -> f64 {
    lex.english_frequency.per_million(word).map_or(1.0, |rate| {
        let zipf = rate.log10() + 3.0;
        ((6.5 - zipf) / 2.0).clamp(0.2, 1.0)
    })
}

struct Occurrence {
    position: usize,
    span: Span,
    paragraph: Span,
    section: Option<usize>,
    opening: Opening,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    Ordinary,
    Quoted,
    Parallel,
}

/// Exact recent occurrences, shared by the streaming and stateless entry points.
pub(crate) struct EchoWindow {
    last: HashMap<Arc<String>, Occurrence>,
    recent: VecDeque<(usize, Arc<String>)>,
    position: usize,
    window: usize,
    min_length: usize,
    include_names: bool,
}

impl EchoWindow {
    pub(crate) fn new(window: usize, min_length: usize, include_names: bool) -> Self {
        Self { last: HashMap::new(), recent: VecDeque::new(), position: 0, window, min_length, include_names }
    }

    pub(crate) fn observe(
        &mut self,
        doc: &Document,
        lex: &Lexicons,
        ignore: &WordSet,
        paragraph: &crate::Paragraph,
        sentence: usize,
        index: usize,
    ) -> Option<Echo> {
        let word = &paragraph.sentences[sentence].words[index];
        let position = self.position;
        self.position += 1;
        if let Some((at, key)) = self.recent.front()
            && position - at > self.window
        {
            if self.last.get(key).is_some_and(|latest| latest.position == *at) {
                self.last.remove(key);
            }
            self.recent.pop_front();
        }
        let elided = lex
            .elided_stopwords
            .then(|| word.lower.split_once('\''))
            .flatten()
            .filter(|(prefix, _)| lex.stopwords.contains(prefix))
            .map(|(_, rest)| rest);
        let lower = elided.unwrap_or(&word.lower);
        if lower.len() < self.min_length
            || lower.chars().take(self.min_length).count() < self.min_length
            || lex.stopwords.contains(lower)
            || ignore.contains(lower)
        {
            return None;
        }
        #[cfg(feature = "graph")]
        if !self.include_names && [lower, super::cast::base(lower)].iter().any(|name| doc.names.contains(*name)) {
            return None;
        }
        #[cfg(not(feature = "graph"))]
        let _ = self.include_names;

        let key = match elided {
            Some(rest) => Arc::new(crate::text::lemma::stem(rest)),
            None => doc.stem_identity(word),
        };
        self.recent.push_back((position, key.clone()));
        let opening = opening(doc, paragraph, sentence, index);
        let previous = self.last.insert(
            key.clone(),
            Occurrence { position, span: word.span, paragraph: paragraph.span, section: paragraph.section, opening },
        )?;
        let distance = position - previous.position;
        if previous.section != paragraph.section
            || (opening == Opening::Parallel && previous.opening == Opening::Parallel)
            || (opening == Opening::Quoted && previous.opening == Opening::Quoted && distance <= 8)
            || (distance == 1 && intentional_pause(doc, previous.span, word.span))
            || distance as f64 > self.window as f64 * salience(lex, lower)
            || (doc.prose[previous.span.end..word.span.start].contains('\n')
                && on_title_line(&doc.prose, previous.paragraph, previous.span)
                && on_title_line(&doc.prose, paragraph.span, word.span))
        {
            return None;
        }
        Some(Echo { word: key.as_str().to_owned(), first: previous.span, second: word.span, distance })
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.last.capacity() * (std::mem::size_of::<(Arc<String>, Occurrence)>() + 1)
            + self.recent.capacity() * std::mem::size_of::<(usize, Arc<String>)>()
    }
}

fn opening(doc: &Document, paragraph: &crate::Paragraph, sentence: usize, index: usize) -> Opening {
    if index >= 2 {
        return Opening::Ordinary;
    }
    let s = &paragraph.sentences[sentence];
    if index == 0 && s.words[0].span.start - s.span.start <= 64 {
        let prefix = &doc.prose[s.span.start..s.words[0].span.start];
        if prefix.trim_end().ends_with(['"', '“', '«', '‘']) {
            return Opening::Quoted;
        }
    }
    if parallel_opening(paragraph, sentence) {
        return Opening::Parallel;
    }
    Opening::Ordinary
}

pub(crate) fn parallel_opening(paragraph: &crate::Paragraph, sentence: usize) -> bool {
    let words = &paragraph.sentences[sentence].words;
    if words.len() < 3 {
        return false;
    }
    let parallel = |candidate: usize| {
        let other = &paragraph.sentences[candidate].words;
        other.len() >= 3
            && Arc::ptr_eq(&other[0].lower, &words[0].lower)
            && Arc::ptr_eq(&other[1].lower, &words[1].lower)
            && !Arc::ptr_eq(&other[2].lower, &words[2].lower)
    };
    let start = sentence.saturating_sub(2);
    let end = (sentence + 3).min(paragraph.sentences.len());
    (start..end).filter(|&i| i != sentence && parallel(i)).take(2).count() == 2
}

/// Whether a sentence cannot belong to a run of similar ones: it opens a parallel, or it is a title.
pub(crate) fn breaks_run(prose: &str, paragraph: &crate::Paragraph, sentence: usize) -> bool {
    parallel_opening(paragraph, sentence) || is_title(prose, &paragraph.sentences[sentence])
}

/// A line of a contents list, a caption, or a heading: every word that matters starts with a capital.
fn is_title(prose: &str, sentence: &crate::Sentence) -> bool {
    titled(sentence.words.iter().map(|word| &prose[word.span.start..word.span.end]))
        .is_some_and(|capitals| capitals > 0)
}

/// Whether the line around a word is a title of two words or more, such as "CHAPTER IV.". A single
/// capitalized word may as well be the end of a wrapped sentence, and a quoted line is speech. Only
/// the word's own paragraph is read, so that an edit elsewhere cannot change the answer.
fn on_title_line(prose: &str, paragraph: Span, word: Span) -> bool {
    let start = prose[paragraph.start..word.start].rfind('\n').map_or(paragraph.start, |at| paragraph.start + at + 1);
    let end = prose[word.end..paragraph.end].find('\n').map_or(paragraph.end, |at| word.end + at);
    if prose[start..end].trim_start().starts_with(['"', '“', '«', '‘']) {
        return false;
    }
    let words = prose[start..end].split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’'));
    titled(words.filter(|word| word.contains(char::is_alphanumeric))).is_some_and(|capitals| capitals > 1)
}

/// How many words start with a capital or a digit, or `None` if any word that matters does not.
fn titled<'a>(words: impl Iterator<Item = &'a str>) -> Option<usize> {
    const MINOR: [&str; 13] = ["a", "an", "and", "at", "by", "for", "in", "of", "on", "or", "the", "to", "with"];
    let mut capitals = 0;
    for word in words {
        if word.starts_with(|c: char| c.is_uppercase() || c.is_numeric()) {
            capitals += 1;
        } else if !MINOR.contains(&word) {
            return None;
        }
    }
    Some(capitals)
}

fn intentional_pause(doc: &Document, first: Span, second: Span) -> bool {
    let gap = &doc.prose[first.end..second.start];
    gap.len() <= 12
        && matches!(gap.trim(), "," | "—" | "–" | "..." | "…")
        && doc.text(first).eq_ignore_ascii_case(doc.text(second))
}
