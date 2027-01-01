use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use foldhash::{HashMap, HashMapExt};
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::{Lexicons, WordSet};
use crate::span::Span;
use crate::text::tokenize::is_cjk_letter;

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
    collect(doc, lex, ignore, EchoWindow::new(window, min_length, include_names))
}

/// Whether the language uses touching pairs of characters for echoes.
pub fn character_pairs(language: &str) -> bool {
    language.split(['-', '_']).next().is_some_and(|primary| primary.eq_ignore_ascii_case("zh"))
}

/// Whether the current read covers the requested name and speech exclusions.
pub fn ready(doc: &Document, config: &crate::AnalysisConfig) -> bool {
    #[cfg(feature = "graph")]
    if !config.include_names
        && !matches!(doc.evidence_status().names, crate::Coverage::Complete | crate::Coverage::Unsupported)
    {
        return false;
    }
    config.echo_dialogue || doc.complete_speech()
}

/// Echoes using the engine's selection and exclusions, with the project's language-specific lexicons.
pub fn configured(doc: &Document, lex: &Lexicons, config: &crate::AnalysisConfig) -> Vec<Echo> {
    if !config.diagnostics.contains(&crate::Diagnostic::Echoes)
        || !config.supports(crate::Diagnostic::Echoes)
        || !ready(doc, config)
    {
        return Vec::new();
    }
    let ignore = WordSet::from_list(config.echo_ignore.iter().map(String::as_str));
    collect(doc, lex, &ignore, EchoWindow::from_config(config))
}

fn collect(doc: &Document, lex: &Lexicons, ignore: &WordSet, mut state: EchoWindow) -> Vec<Echo> {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comparison {
    Stem,
    Whole,
    Characters,
}

/// Exact recent occurrences, shared by the streaming and stateless entry points.
pub(crate) struct EchoWindow {
    last: HashMap<Arc<String>, Occurrence>,
    recent: VecDeque<(usize, Arc<String>)>,
    position: usize,
    window: usize,
    min_length: usize,
    include_names: bool,
    include_dialogue: bool,
    comparison: Comparison,
}

impl EchoWindow {
    pub(crate) fn from_config(config: &crate::AnalysisConfig) -> Self {
        Self::configured(
            config.echo_window,
            config.echo_min_length,
            config.include_names,
            config.echo_dialogue,
            &config.language,
        )
    }

    pub(crate) fn new(window: usize, min_length: usize, include_names: bool) -> Self {
        Self::configured(window, min_length, include_names, true, "en")
    }

    fn configured(
        window: usize,
        min_length: usize,
        include_names: bool,
        include_dialogue: bool,
        language: &str,
    ) -> Self {
        let primary = language.split(['-', '_']).next().unwrap_or(language);
        let comparison = if character_pairs(language) {
            Comparison::Characters
        } else if primary.eq_ignore_ascii_case("en") || primary.eq_ignore_ascii_case("und") {
            Comparison::Stem
        } else {
            Comparison::Whole
        };
        Self {
            last: HashMap::new(),
            recent: VecDeque::new(),
            position: 0,
            window,
            min_length,
            include_names,
            include_dialogue,
            comparison,
        }
    }

    pub(crate) fn unit(&self) -> &'static str {
        if self.comparison == Comparison::Characters { "characters" } else { "words" }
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
        let words = &paragraph.sentences[sentence].words;
        let word = &words[index];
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
        let (span, lower, elided) = if self.comparison == Comparison::Characters {
            let next = words.get(index + 1)?;
            if word.span.end != next.span.start
                || [word, next].iter().any(|w| !w.lower.chars().all(is_cjk_letter) || lex.stopwords.contains(&w.lower))
            {
                return None;
            }
            let span = Span::new(word.span.start, next.span.end);
            (span, doc.text(span), false)
        } else {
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
            {
                return None;
            }
            (word.span, lower, elided.is_some())
        };
        if ignore.contains(lower) || (!self.include_dialogue && doc.overlaps_dialogue(span)) {
            return None;
        }
        #[cfg(feature = "graph")]
        if !self.include_names && [lower, super::cast::base(lower)].iter().any(|name| doc.names.contains(*name)) {
            return None;
        }
        #[cfg(not(feature = "graph"))]
        let _ = self.include_names;

        let key = match self.comparison {
            Comparison::Stem if elided => Arc::new(crate::text::lemma::stem(lower)),
            Comparison::Stem => doc.stem_identity(word),
            Comparison::Whole if !elided => Arc::clone(&word.lower),
            Comparison::Whole | Comparison::Characters => Arc::new(lower.to_owned()),
        };
        self.recent.push_back((position, key.clone()));
        let opening = if self.comparison == Comparison::Characters {
            Opening::Ordinary
        } else {
            opening(doc, paragraph, sentence, index)
        };
        let previous = self.last.insert(
            key.clone(),
            Occurrence { position, span, paragraph: paragraph.span, section: paragraph.section, opening },
        )?;
        let distance = position - previous.position;
        if previous.section != paragraph.section {
            return None;
        }
        if self.comparison == Comparison::Characters {
            if distance < 2 {
                return None;
            }
        } else if (opening == Opening::Parallel && previous.opening == Opening::Parallel)
            || (opening == Opening::Quoted && previous.opening == Opening::Quoted && distance <= 8)
            || (distance == 1 && intentional_pause(doc, previous.span, span))
            || distance as f64 > self.window as f64 * salience(lex, lower)
            || (doc.prose[previous.span.end..span.start].contains('\n')
                && on_title_line(&doc.prose, previous.paragraph, previous.span)
                && on_title_line(&doc.prose, paragraph.span, span))
        {
            return None;
        }
        Some(Echo { word: key.as_str().to_owned(), first: previous.span, second: span, distance })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn chinese_echoes_need_touching_nonoverlapping_content_pairs() {
        let lex = Lexicons::shared();
        let ignore = WordSet::default();
        let text = "风吹过山谷，雪落在山谷。";
        let mut doc = Document::mechanical("t", text, Format::Plain);
        let scan = |doc: &Document, window, ignore: &WordSet| {
            collect(doc, &lex, ignore, EchoWindow::configured(window, 4, true, false, "zh-Hant"))
        };
        for window in [4, 5, 6] {
            let echoes = scan(&doc, window, &ignore);
            assert_eq!(echoes.len(), usize::from(window >= 5));
            if let Some(found) = echoes.first() {
                assert_eq!(found.distance, 5);
                assert_eq!(found.first.start, text.find("山谷").unwrap());
                assert_eq!(found.second.start, text.rfind("山谷").unwrap());
                assert_eq!(doc.text(found.second), "山谷");
            }
        }
        assert!(scan(&doc, 5, &WordSet::from_list(["山谷"])).is_empty());
        let end = text.rfind('谷').unwrap();
        doc.dialogue = vec![Span::new(end, end + '谷'.len_utf8())];
        assert!(scan(&doc, 5, &ignore).is_empty());
        for text in ["山山山", "山谷 山 谷", "山谷 山a谷", "山。山。"] {
            let doc = Document::mechanical("t", text, Format::Plain);
            assert!(scan(&doc, 6, &ignore).is_empty(), "{text}");
        }
    }

    #[test]
    fn skipped_dialogue_still_counts_toward_distance() {
        let mut doc = Document::mechanical("t", "quartzite quartzite quartzite", Format::Plain);
        let middle = doc.words().nth(1).unwrap().span;
        doc.dialogue = vec![middle];
        let lex = Lexicons::shared();
        let scan = |window, dialogue| {
            collect(&doc, &lex, &WordSet::default(), EchoWindow::configured(window, 4, true, dialogue, "en"))
        };
        assert!(scan(1, false).is_empty());
        let echoes = scan(2, false);
        assert_eq!(echoes.len(), 1);
        assert_eq!(echoes[0].distance, 2);
        assert_eq!(scan(2, true).len(), 2);
    }

    #[test]
    fn non_english_words_do_not_lose_plural_endings() {
        let doc = Document::mechanical("t", "lanterne lanternes lanterne", Format::Plain);
        let lex = Lexicons::shared().for_language("fr").unwrap();
        let found = collect(&doc, &lex, &WordSet::default(), EchoWindow::configured(2, 4, true, true, "fr"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].distance, 2);
    }
}
